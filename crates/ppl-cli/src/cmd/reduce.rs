//! `ppl reduce`: shrink a program while a test command still passes, for a
//! minimal reproduction of a bug.
//!
//! First whole functions, declarations and statements are deleted by their
//! syntax-tree spans, largest first, in rounds until none can go; then
//! lines, in chunks that halve down to single lines. A candidate is kept
//! when the test still exits 0. The input file is only read.

use std::collections::HashSet;
use std::fs::File;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use clap::Args;
use ppl_syntax::ast::{Item, Stmt, StmtKind};

use super::common::exit;

#[derive(Args, Debug)]
pub struct ReduceOpts {
    /// The program to shrink (.ppl, .txt or .hpprgm). It is only read.
    pub file: PathBuf,
    /// Where to write the result [default: `<stem>.reduced.ppl` beside FILE].
    #[arg(short, long, value_name = "FILE")]
    pub out: Option<PathBuf>,
    /// Seconds one test run may take; a slower run counts as not passing.
    #[arg(long, value_name = "SECS", default_value_t = 60.0)]
    pub timeout_s: f64,
    /// The test, last on the command line: a command and its arguments
    /// that exits 0 while the bug is still there. The candidate's path
    /// replaces an argument `{}`, or is added at the end. The candidate
    /// keeps FILE's name, so `ppl run` still picks the same entry function.
    #[arg(
        long = "test",
        required = true,
        num_args = 1..,
        allow_hyphen_values = true,
        value_name = "CMD"
    )]
    pub test: Vec<String>,
}

/// Decides whether a candidate still shows the bug.
pub(crate) trait Test {
    fn passes(&mut self, text: &str) -> Result<bool, String>;
    /// A smaller candidate was kept.
    fn kept(&mut self, _what: std::fmt::Arguments<'_>) {}
}

/// Runs the test on candidates, never twice on the same text.
struct Tester {
    command: Vec<String>,
    candidate: PathBuf,
    /// The last run's stdout and stderr.
    output: PathBuf,
    timeout: Duration,
    runs: usize,
    tried: HashSet<u64>,
    /// How the last run ended, for the error when the input fails.
    last: String,
}

fn fingerprint(text: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl Test for Tester {
    /// Whether the test passes on `text`. A candidate tried before counts
    /// as failing: it was tried because it was smaller, and it was not kept.
    fn passes(&mut self, text: &str) -> Result<bool, String> {
        if !self.tried.insert(fingerprint(text)) {
            return Ok(false);
        }
        std::fs::write(&self.candidate, text)
            .map_err(|e| format!("cannot write {}: {e}", self.candidate.display()))?;
        let path = self.candidate.display().to_string();
        let placeholder = self.command[1..].iter().any(|a| a == "{}");
        let mut args: Vec<String> = self.command[1..]
            .iter()
            .map(|a| if a == "{}" { path.clone() } else { a.clone() })
            .collect();
        if !placeholder {
            args.push(path);
        }
        let log = File::create(&self.output)
            .and_then(|f| Ok((f.try_clone()?, f)))
            .map_err(|e| format!("cannot create {}: {e}", self.output.display()))?;
        let mut command = Command::new(&self.command[0]);
        command
            .args(&args)
            .stdin(Stdio::null())
            .stdout(log.0)
            .stderr(log.1);
        // Its own process group, so a timeout stops what the test started.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command
            .spawn()
            .map_err(|e| format!("cannot run the test `{}`: {e}", self.command[0]))?;
        self.runs += 1;
        let deadline = Instant::now() + self.timeout;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    self.last = format!("{status}");
                    return Ok(status.success());
                }
                Ok(None) if Instant::now() >= deadline => {
                    kill(&mut child);
                    self.last = format!("timed out after {:.1} s", self.timeout.as_secs_f64());
                    return Ok(false);
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
                Err(e) => return Err(format!("cannot wait for the test: {e}")),
            }
        }
    }

    fn kept(&mut self, what: std::fmt::Arguments<'_>) {
        eprintln!("kept: {what}");
    }
}

impl Tester {
    /// The end of the last run's output.
    fn output_tail(&self, lines: usize) -> String {
        let text = std::fs::read_to_string(&self.output).unwrap_or_default();
        let all: Vec<&str> = text.lines().collect();
        all[all.len().saturating_sub(lines)..].join("\n")
    }
}

/// Stops a timed-out test and whatever it started.
fn kill(child: &mut Child) {
    #[cfg(unix)]
    if let Ok(group) = i32::try_from(child.id()) {
        // SAFETY: signals the process group the test was started in.
        unsafe {
            libc::killpg(group, libc::SIGKILL);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// A piece of the program that may be deleted whole.
#[derive(Clone, Copy, Debug)]
struct Piece {
    start: usize,
    end: usize,
    what: &'static str,
}

fn statements(body: &[Stmt], out: &mut Vec<Piece>) {
    for stmt in body {
        out.push(Piece {
            start: stmt.span.start as usize,
            end: stmt.span.end as usize,
            what: "statement",
        });
        match &stmt.kind {
            StmtKind::Block(b) => statements(b, out),
            StmtKind::If {
                then_body,
                else_body,
                ..
            } => {
                statements(then_body, out);
                statements(else_body.as_deref().unwrap_or_default(), out);
            }
            StmtKind::Case { arms, default } => {
                for (_, arm) in arms {
                    statements(arm, out);
                }
                statements(default.as_deref().unwrap_or_default(), out);
            }
            StmtKind::IfErr {
                body,
                handler,
                else_body,
            } => {
                statements(body, out);
                statements(handler, out);
                statements(else_body.as_deref().unwrap_or_default(), out);
            }
            StmtKind::For { body, .. }
            | StmtKind::While { body, .. }
            | StmtKind::Repeat { body, .. } => statements(body, out),
            _ => {}
        }
    }
}

/// Every item and statement of `text`, largest first.
fn pieces(text: &str) -> Vec<Piece> {
    let (program, _) = ppl_syntax::parse(text);
    let mut out = vec![];
    for item in &program.items {
        let (span, what) = match item {
            Item::Function(f) => {
                statements(&f.body, &mut out);
                (f.span, "function")
            }
            Item::ForwardDecl { span, .. } => (*span, "forward declaration"),
            Item::Globals { span, .. } => (*span, "file-level variable declaration"),
            Item::CasBlock { span, .. } => (*span, "#cas block"),
        };
        out.push(Piece {
            start: span.start as usize,
            end: span.end as usize,
            what,
        });
    }
    out.retain(|p| p.start < p.end && p.end <= text.len());
    out.sort_by_key(|p| std::cmp::Reverse(p.end - p.start));
    out
}

/// The bytes that deleting `piece` removes: its span and the `;` after it.
fn removal(text: &str, piece: Piece) -> Option<(usize, usize)> {
    let (start, end) = (piece.start, piece.end);
    if !text.is_char_boundary(start) || !text.is_char_boundary(end) {
        return None;
    }
    let after = text[end..].trim_start_matches([' ', '\t']);
    let end = if after.starts_with(';') {
        text.len() - after.len() + 1
    } else {
        end
    };
    Some((start, end))
}

fn line_of(text: &str, offset: usize) -> usize {
    text[..offset.min(text.len())].matches('\n').count() + 1
}

/// Deletes syntax-tree pieces, largest first, in rounds: within a round
/// the remaining spans are moved instead of parsing again.
pub(crate) fn reduce_pieces(mut text: String, tester: &mut impl Test) -> Result<String, String> {
    loop {
        let mut deleted = false;
        let mut todo = pieces(&text);
        let mut next = 0;
        while next < todo.len() {
            let piece = todo[next];
            next += 1;
            let Some((start, end)) = removal(&text, piece) else {
                continue;
            };
            let candidate = format!("{}{}", &text[..start], &text[end..]);
            if candidate.trim().is_empty() || !tester.passes(&candidate)? {
                continue;
            }
            tester.kept(format_args!(
                "deleted a {} at line {} ({} bytes left)",
                piece.what,
                line_of(&text, start),
                candidate.len()
            ));
            text = candidate;
            deleted = true;
            let removed = end - start;
            // Pieces inside the deleted text are gone; larger pieces around
            // it were tried earlier in this round.
            todo = todo[next..]
                .iter()
                .filter_map(|p| {
                    if p.end <= start {
                        Some(*p)
                    } else if p.start >= end {
                        Some(Piece {
                            start: p.start - removed,
                            end: p.end - removed,
                            ..*p
                        })
                    } else {
                        None
                    }
                })
                .collect();
            next = 0;
        }
        if !deleted {
            return Ok(text);
        }
    }
}

/// Deletes lines, in chunks that halve down to one line.
pub(crate) fn reduce_lines(text: &str, tester: &mut impl Test) -> Result<String, String> {
    let mut lines: Vec<&str> = text.lines().collect();
    let mut chunk = (lines.len() / 2).max(1);
    loop {
        let mut deleted = false;
        let mut i = 0;
        while i < lines.len() {
            let end = (i + chunk).min(lines.len());
            let mut candidate = lines[..i].to_vec();
            candidate.extend_from_slice(&lines[end..]);
            let joined = candidate.join("\n") + "\n";
            if !joined.trim().is_empty() && tester.passes(&joined)? {
                tester.kept(format_args!(
                    "deleted line(s) {}..={} ({} bytes left)",
                    i + 1,
                    end,
                    joined.len()
                ));
                lines = candidate;
                deleted = true;
            } else {
                i += chunk;
            }
        }
        if !deleted {
            if chunk == 1 {
                return Ok(lines.join("\n") + "\n");
            }
            chunk /= 2;
        }
    }
}

fn default_out(file: &Path) -> PathBuf {
    let stem = file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("program");
    file.with_file_name(format!("{stem}.reduced.ppl"))
}

/// The EXPORT function `ppl run` chose by FILE's name, when the result's
/// own name would make it choose another.
fn entry_to_name(reduced: &str, stem: &str, out: &Path) -> Option<String> {
    let out_stem = out.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let (program, _) = ppl_syntax::parse(reduced);
    let exported: Vec<&str> = program
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Function(f) if f.exported => Some(f.name.name.as_str()),
            _ => None,
        })
        .collect();
    let by_name = |s: &str| exported.iter().find(|n| n.eq_ignore_ascii_case(s));
    let chosen = by_name(stem)?;
    let then = by_name(out_stem).or(exported.first())?;
    (then != chosen).then(|| chosen.to_string())
}

pub fn run(o: ReduceOpts) -> u8 {
    let source = match ppl_engine::source::Source::file(&o.file) {
        Ok(source) => source,
        Err(e) => {
            eprintln!("error: {e}");
            return exit::IO;
        }
    };
    let out = o.out.clone().unwrap_or_else(|| default_out(&o.file));
    if super::unified::same_path(&o.file, &out) {
        eprintln!("error: the result would overwrite the input; choose another --out");
        return exit::USAGE;
    }
    let Some(timeout) = Duration::try_from_secs_f64(o.timeout_s)
        .ok()
        .filter(|t| !t.is_zero())
    else {
        eprintln!("error: --timeout-s must be positive");
        return exit::USAGE;
    };
    let stem = o
        .file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("program")
        .to_owned();
    let work = match tempfile::Builder::new().prefix("ppl-reduce-").tempdir() {
        Ok(dir) => dir,
        Err(e) => {
            eprintln!("error: cannot create a working directory: {e}");
            return exit::IO;
        }
    };
    let mut tester = Tester {
        command: o.test.clone(),
        candidate: work.path().join(format!("{stem}.ppl")),
        output: work.path().join("test-output.txt"),
        timeout,
        runs: 0,
        tried: HashSet::new(),
        last: String::new(),
    };
    let started = Instant::now();
    let original = source.text;
    let result = (|| -> Result<Option<String>, String> {
        if !tester.passes(&original)? {
            return Ok(None);
        }
        let text = reduce_pieces(original.clone(), &mut tester)?;
        reduce_lines(&text, &mut tester).map(Some)
    })();
    match result {
        Ok(None) => {
            eprintln!(
                "error: the test does not pass on {} ({}); it must exit 0 while the bug is there",
                o.file.display(),
                tester.last
            );
            let tail = tester.output_tail(20);
            if !tail.is_empty() {
                eprintln!("its output ended with:\n{tail}");
            }
            exit::USAGE
        }
        Ok(Some(reduced)) => {
            if let Err(e) = std::fs::write(&out, &reduced) {
                eprintln!("error: cannot write {}: {e}", out.display());
                return exit::IO;
            }
            eprintln!(
                "reduced {} lines ({} bytes) to {} lines ({} bytes) in {} test runs, {:.1} s: {}",
                original.lines().count(),
                original.len(),
                reduced.lines().count(),
                reduced.len(),
                tester.runs,
                started.elapsed().as_secs_f64(),
                out.display()
            );
            if let Some(entry) = entry_to_name(&reduced, &stem, &out) {
                eprintln!(
                    "note: `ppl run` chooses the EXPORT function named like the file; \
                     run the result with --entry {entry}"
                );
            }
            exit::OK
        }
        Err(e) => {
            eprintln!("error: {e}");
            exit::IO
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(text: &str, wanted: &str) -> Piece {
        pieces(text)
            .into_iter()
            .find(|p| &text[p.start..p.end] == wanted)
            .unwrap_or_else(|| panic!("no piece {wanted:?}"))
    }

    #[test]
    fn deleting_a_statement_takes_its_semicolon() {
        let text = "EXPORT F() BEGIN LOCAL a:=1; a:=a+1 ; RETURN a; END;";
        let (start, end) = removal(text, piece(text, "a:=a+1")).unwrap();
        assert_eq!(
            format!("{}{}", &text[..start], &text[end..]),
            "EXPORT F() BEGIN LOCAL a:=1;  RETURN a; END;"
        );
    }

    #[test]
    fn pieces_come_largest_first_and_include_nested_statements() {
        let text = "EXPORT F() BEGIN IF 1 THEN RETURN 2; END; RETURN 3; END;";
        let found: Vec<&str> = pieces(text).iter().map(|p| &text[p.start..p.end]).collect();
        assert!(found[0].starts_with("EXPORT F()"), "{found:?}");
        assert!(found.contains(&"RETURN 2"), "{found:?}");
        assert!(found.windows(2).all(|w| w[0].len() >= w[1].len()));
    }

    #[test]
    fn the_entry_is_named_when_the_result_would_run_another_function() {
        let text = "EXPORT A() BEGIN END; EXPORT BUG() BEGIN END;";
        let out = Path::new("BUG.reduced.ppl");
        assert_eq!(entry_to_name(text, "BUG", out).as_deref(), Some("BUG"));
        assert_eq!(entry_to_name(text, "A", out), None);
        assert_eq!(entry_to_name(text, "BUG", Path::new("bug.ppl")), None);
    }
}
