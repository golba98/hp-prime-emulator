//! `ppl diag-parity fuzz`: many generated programs on the native analyzer
//! and on the original firmware compiler, called directly.
//!
//! Several firmware sessions scan at the same time. What differs is grouped
//! by likely cause, and one program of each of the largest groups is shrunk.
//! The shrunk program is checked again on a newly booted firmware, so that a
//! difference caused by an earlier check in the same session shows.
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ppl_compat::diag_fuzz::{Family, Plan, tokens};
use ppl_compat::diag_parity::{NativeResult, Outcome, analyze_native};
use ppl_engine::Cancellation;
use ppl_engine::direct_check::DirectChecker;
use ppl_engine::firmware::Options;
use serde::Serialize;

use super::reduce;

/// Existing programs that are checked unchanged and mutated.
const POOL: &[&str] = &[
    "tests/diagnostics/cases",
    "tests/hpprgm/sources",
    "tests/hpprgm/files",
    "tests/runtime/programs",
    "tests/runtime-m14/programs",
    "tests/compat/programs",
    "crates/prime-emulator/tests/fixtures/m7",
    "examples",
];
const CHECK_LIMIT: Duration = Duration::from_secs(30);
/// Firmware checks one shrink may use.
const SHRINK_CHECKS: usize = 250;

#[derive(Debug, clap::Args)]
pub struct FuzzOpts {
    /// The run's seed; with the index in a finding it reproduces a program.
    #[arg(long, default_value_t = 1)]
    pub seed: u64,
    /// Programs to check. The existing programs and the built-ins with every
    /// argument count come first, so a run is never smaller than those.
    #[arg(long, default_value_t = 20_000)]
    pub count: usize,
    /// Firmware sessions used at the same time.
    #[arg(long, default_value_t = 4, value_parser = clap::value_parser!(u8).range(1..=8))]
    pub jobs: u8,
    /// Where the findings and the summary go.
    #[arg(long, default_value = "artifacts/diag-fuzz")]
    pub out: PathBuf,
    /// More names, one per line, to call like the built-ins.
    #[arg(long)]
    pub names: Option<PathBuf>,
    /// Shrink an example of this many groups, the largest first.
    #[arg(long, default_value_t = 40, value_name = "GROUPS")]
    pub shrink: usize,
    /// Check only this program of the run and print it.
    #[arg(long, value_name = "INDEX")]
    pub only: Option<usize>,
}

/// What the firmware compiler said.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Firmware {
    accepted: bool,
    line: Option<u32>,
    column: Option<u32>,
}

#[derive(Clone, Debug, Serialize)]
struct Finding {
    /// `seed:index`.
    id: String,
    family: Family,
    label: String,
    outcome: Outcome,
    /// Groups findings with the same likely cause.
    group: String,
    firmware: Firmware,
    native: NativeResult,
    source: String,
}

#[derive(Debug, Serialize)]
struct Group {
    group: String,
    outcome: Outcome,
    findings: usize,
    /// Distinct labels, for the built-ins and existing programs.
    labels: Vec<String>,
    example: String,
    /// The shrunk example and both verdicts on it.
    #[serde(skip_serializing_if = "Option::is_none")]
    reduced: Option<Reduced>,
}

#[derive(Clone, Debug, Serialize)]
struct Reduced {
    source: String,
    firmware: Firmware,
    native: NativeResult,
    /// A session that ran none of the scan or the shrinking said the same.
    confirmed: bool,
}

/// One firmware session that is replaced when it fails.
struct Oracle<'a> {
    options: &'a Options,
    checker: Option<DirectChecker>,
}

impl Oracle<'_> {
    fn check(&mut self, source: &str) -> Result<Firmware, String> {
        let mut last = String::new();
        for _ in 0..2 {
            if self.checker.is_none() {
                self.checker = Some(DirectChecker::start(self.options)?);
            }
            let checker = self.checker.as_ref().expect("just started");
            match checker.check(source, CHECK_LIMIT, &Cancellation::default()) {
                Ok(verdict) => {
                    let first = verdict.diagnostics.first();
                    return Ok(Firmware {
                        accepted: verdict.accepted,
                        line: first.and_then(|d| d.line),
                        column: first.and_then(|d| d.column),
                    });
                }
                // No verdict: never taken for either answer.
                Err(error) => {
                    last = error;
                    self.checker = None;
                }
            }
        }
        Err(last)
    }
}

fn outcome(firmware: &Firmware, native: &NativeResult) -> Outcome {
    match (firmware.accepted, native.accepted) {
        (true, true) => Outcome::Match,
        (true, false) => Outcome::FalseRejection,
        (false, true) => Outcome::MissedError,
        (false, false) => {
            let at = native.first_error.as_ref().map(|e| (e.line, e.column));
            if at.is_some() && at == firmware.line.zip(firmware.column) {
                Outcome::Match
            } else {
                Outcome::LocationDiffers
            }
        }
    }
}

/// A token without the parts that vary between programs with one cause.
fn shape(token: &str) -> String {
    let first = token.chars().next().unwrap_or(' ');
    if first == '"' {
        "STRING".into()
    } else if first.is_ascii_digit() {
        "NUMBER".into()
    } else if (first.is_alphabetic() || first == '_')
        && ppl_syntax::lexer::Keyword::from_upper(token).is_none()
    {
        "name".into()
    } else {
        token.into()
    }
}

/// The tokens before and at a reported position.
fn context(source: &str, line: Option<u32>, column: Option<u32>) -> String {
    let (Some(line), Some(column)) = (line, column) else {
        return "nowhere".into();
    };
    let offset: usize = source
        .split_inclusive('\n')
        .take(line as usize - 1)
        .map(str::len)
        .sum::<usize>()
        + source
            .split_inclusive('\n')
            .nth(line as usize - 1)
            .unwrap_or("")
            .chars()
            .take(column as usize - 1)
            .map(char::len_utf8)
            .sum::<usize>();
    let (mut at, mut before, mut found) = (0, String::from("start"), String::from("end"));
    for token in tokens(source) {
        let end = at + token.len();
        if !token.trim().is_empty() {
            if end > offset {
                found = shape(token);
                break;
            }
            before = shape(token);
        }
        at = end;
    }
    format!("{before} | {found}")
}

/// A native message without the names and numbers in it.
fn message_shape(message: &str) -> String {
    let mut out = String::new();
    for (i, part) in message.split('`').enumerate() {
        out.push_str(if i % 2 == 1 { "`…`" } else { part });
    }
    let mut digits = false;
    out.chars()
        .filter_map(|c| {
            let digit = c.is_ascii_digit();
            let first = digit && !digits;
            digits = digit;
            if first {
                Some('#')
            } else {
                (!digit).then_some(c)
            }
        })
        .collect()
}

fn group(outcome: Outcome, firmware: &Firmware, native: &NativeResult, source: &str) -> String {
    let at = || context(source, firmware.line, firmware.column);
    let native = native
        .first_error
        .as_ref()
        .map(|e| format!("{} {}", e.code, message_shape(&e.message)));
    match outcome {
        Outcome::MissedError => format!("missed-error at {}", at()),
        Outcome::FalseRejection => format!("false-rejection {}", native.unwrap_or_default()),
        _ => format!(
            "{} at {}: {}",
            outcome.as_str(),
            at(),
            native.unwrap_or_default()
        ),
    }
}

/// The native analyzer's answer, or its panic as one more kind of error.
fn native(source: &str) -> NativeResult {
    std::panic::catch_unwind(|| analyze_native("fuzz", source)).unwrap_or(NativeResult {
        accepted: false,
        first_error: Some(ppl_compat::diag_parity::NativeError {
            code: "panic".into(),
            class: "panic".into(),
            message: "the native analyzer panicked".into(),
            line: 0,
            column: 0,
        }),
        additional_errors: 0,
        warnings: 0,
    })
}

/// Keeps a candidate that is still in the finding's group. The same outcome
/// alone is not enough: shrinking then ends at some other, shorter bug.
struct Shrink<'a, 'b> {
    oracle: &'a mut Oracle<'b>,
    group: String,
    code: Option<String>,
    checks: usize,
    tried: HashSet<String>,
}

impl reduce::Test for Shrink<'_, '_> {
    fn passes(&mut self, text: &str) -> Result<bool, String> {
        if self.checks >= SHRINK_CHECKS || !self.tried.insert(text.to_owned()) {
            return Ok(false);
        }
        // The native side is a thousand times faster: ask it first.
        let native = native(text);
        let code = native.first_error.as_ref().map(|e| e.code.clone());
        if code != self.code {
            return Ok(false);
        }
        self.checks += 1;
        // A candidate the firmware gives no verdict on is not the finding.
        Ok(self.oracle.check(text).is_ok_and(|firmware| {
            let outcome = outcome(&firmware, &native);
            outcome != Outcome::Match && group(outcome, &firmware, &native, text) == self.group
        }))
    }
}

/// Deletes single tokens, last first, until none can go. Spaces stay, so the
/// result is still readable.
fn reduce_tokens(mut text: String, test: &mut impl reduce::Test) -> Result<String, String> {
    loop {
        let mut deleted = false;
        let mut index = tokens(&text).len();
        while index > 0 {
            index -= 1;
            let mut parts = tokens(&text);
            if index >= parts.len() || parts[index].trim().is_empty() {
                continue;
            }
            parts.remove(index);
            let candidate = parts.concat();
            if !candidate.trim().is_empty() && test.passes(&candidate)? {
                text = candidate;
                deleted = true;
            }
        }
        if !deleted {
            return Ok(text);
        }
    }
}

fn shrink(finding: &Finding, oracle: &mut Oracle<'_>) -> Result<Reduced, String> {
    let mut test = Shrink {
        oracle,
        group: finding.group.clone(),
        code: finding.native.first_error.as_ref().map(|e| e.code.clone()),
        checks: 0,
        tried: HashSet::new(),
    };
    let text = reduce::reduce_pieces(finding.source.clone(), &mut test)?;
    let text = reduce::reduce_lines(&text, &mut test)?;
    let source = reduce_tokens(text, &mut test)?;
    // The last kept text, or the finding itself when nothing could go.
    let firmware = oracle.check(&source)?;
    let native = native(&source);
    Ok(Reduced {
        source,
        firmware,
        native,
        confirmed: false,
    })
}

fn pool() -> (Vec<(String, String)>, usize) {
    let mut out = Vec::new();
    let mut unreadable = 0;
    for directory in POOL {
        let mut files: Vec<PathBuf> = std::fs::read_dir(directory)
            .map(|entries| entries.filter_map(|e| Some(e.ok()?.path())).collect())
            .unwrap_or_default();
        files.retain(|path| {
            path.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| ["ppl", "hpprgm", "txt"].contains(&e.to_lowercase().as_str()))
        });
        files.sort();
        for path in files {
            // Damaged containers are test inputs of the importer.
            match ppl_engine::source::Source::file(&path) {
                Ok(source) if !source.text.contains('\0') => {
                    out.push((path.display().to_string(), source.text.replace('\r', "")));
                }
                _ => unreadable += 1,
            }
        }
    }
    (out, unreadable)
}

fn names(file: Option<&Path>) -> Result<Vec<String>, String> {
    let mut names: Vec<String> = ppl_compiler::builtins::BUILTINS
        .iter()
        .map(|spec| spec.name.to_string())
        .chain(ppl_compiler::catalog::entries().map(|entry| entry.name.to_string()))
        .collect();
    if let Some(file) = file {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        names.extend(text.lines().map(str::trim).map(str::to_owned));
    }
    let mut seen = HashSet::new();
    names.retain(|name| !name.is_empty() && seen.insert(name.clone()));
    Ok(names)
}

/// Runs `work` on `jobs` threads, each with its own firmware session.
fn on_sessions(options: &Options, jobs: usize, work: impl Fn(&mut Oracle<'_>) + Sync) {
    std::thread::scope(|scope| {
        for _ in 0..jobs {
            scope.spawn(|| {
                work(&mut Oracle {
                    options,
                    checker: None,
                });
            });
        }
    });
}

pub fn run(o: &FuzzOpts) -> Result<u8, String> {
    let started = Instant::now();
    let options = ppl_engine::checking::configured_firmware()
        .ok_or("the G1 firmware is not configured (see `ppl doctor --engine firmware`)")?;
    let (pool, unreadable) = pool();
    let plan = Plan {
        seed: o.seed,
        count: o.count,
        pool,
        names: names(o.names.as_deref())?,
    };
    if let Some(index) = o.only {
        return only(&plan, index, &options);
    }
    std::fs::create_dir_all(&o.out).map_err(|e| format!("{}: {e}", o.out.display()))?;
    eprintln!(
        "{} programs: {} existing ({unreadable} files hold no readable source), {} names, seed {}",
        plan.len(),
        plan.pool.len(),
        plan.names.len(),
        plan.seed
    );

    let next = AtomicUsize::new(0);
    let findings: Mutex<Vec<(usize, Finding)>> = Mutex::default();
    let failures: Mutex<Vec<serde_json::Value>> = Mutex::default();
    let families: Mutex<BTreeMap<Family, usize>> = Mutex::default();
    let jobs = usize::from(o.jobs);
    on_sessions(&options, jobs, |oracle| {
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            if index >= plan.len() {
                return;
            }
            let sample = plan.sample(index);
            *families.lock().unwrap().entry(sample.family).or_insert(0) += 1;
            let id = format!("{}:{index}", plan.seed);
            let firmware = match oracle.check(&sample.source) {
                Ok(firmware) => firmware,
                Err(error) => {
                    failures.lock().unwrap().push(serde_json::json!({
                        "id": id, "label": sample.label, "error": error, "source": sample.source,
                    }));
                    continue;
                }
            };
            let native = native(&sample.source);
            let outcome = outcome(&firmware, &native);
            if outcome != Outcome::Match {
                let finding = Finding {
                    id,
                    family: sample.family,
                    label: sample.label,
                    outcome,
                    group: group(outcome, &firmware, &native, &sample.source),
                    firmware,
                    native,
                    source: sample.source,
                };
                findings.lock().unwrap().push((index, finding));
            }
            if (index + 1) % 5000 == 0 {
                eprintln!("{} checked, {:.0?}", index + 1, started.elapsed());
            }
        }
    });
    let mut findings = findings.into_inner().unwrap();
    findings.sort_by_key(|(index, _)| *index);
    let findings: Vec<Finding> = findings.into_iter().map(|(_, finding)| finding).collect();
    let failures = failures.into_inner().unwrap();

    let mut groups: BTreeMap<&str, Vec<&Finding>> = BTreeMap::new();
    for finding in &findings {
        groups.entry(&finding.group).or_default().push(finding);
    }
    let mut groups: Vec<Vec<&Finding>> = groups.into_values().collect();
    groups.sort_by_key(|all| std::cmp::Reverse(all.len()));
    // The shortest program is the cheapest to shrink.
    let examples: Vec<&Finding> = groups
        .iter()
        .map(|all| {
            *all.iter()
                .min_by_key(|f| f.source.len())
                .expect("not empty")
        })
        .collect();
    let reduced: Mutex<BTreeMap<usize, Reduced>> = Mutex::default();
    let shrunk = o.shrink.min(examples.len());
    if shrunk > 0 {
        let queue: Mutex<VecDeque<usize>> = Mutex::new((0..shrunk).collect());
        on_sessions(&options, jobs.min(shrunk), |oracle| {
            loop {
                let Some(at) = queue.lock().unwrap().pop_front() else {
                    return;
                };
                if let Ok(result) = shrink(examples[at], oracle) {
                    reduced.lock().unwrap().insert(at, result);
                }
            }
        });
        // Once more on a session that ran none of the scan and none of the
        // shrinking, only the finished examples.
        on_sessions(&options, 1, |oracle| {
            for result in reduced.lock().unwrap().values_mut() {
                result.confirmed = oracle
                    .check(&result.source)
                    .is_ok_and(|firmware| firmware == result.firmware);
            }
        });
    }
    let mut reduced = reduced.into_inner().unwrap();
    let report: Vec<Group> = groups
        .iter()
        .enumerate()
        .map(|(at, all)| {
            let labels: std::collections::BTreeSet<&str> = all
                .iter()
                .filter(|f| matches!(f.family, Family::Real | Family::Builtin))
                .map(|f| f.label.as_str())
                .collect();
            Group {
                group: all[0].group.clone(),
                outcome: all[0].outcome,
                findings: all.len(),
                labels: labels.into_iter().map(str::to_owned).collect(),
                example: examples[at].id.clone(),
                reduced: reduced.remove(&at),
            }
        })
        .collect();

    let mut outcomes: BTreeMap<&str, usize> = BTreeMap::new();
    for finding in &findings {
        *outcomes.entry(finding.outcome.as_str()).or_insert(0) += 1;
    }
    let summary = serde_json::json!({
        "seed": plan.seed,
        "checked": plan.len() - failures.len(),
        "families": families.into_inner().unwrap().iter()
            .map(|(family, n)| (serde_json::to_value(family).unwrap().as_str().unwrap().to_owned(), n))
            .collect::<BTreeMap<_, _>>(),
        "differences": findings.len(),
        "outcomes": outcomes,
        "no_verdict": failures,
        "seconds": started.elapsed().as_secs_f64(),
        "groups": report,
    });
    let write = |name: &str, text: String| {
        let path = o.out.join(name);
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
    };
    let lines: Vec<String> = findings
        .iter()
        .map(|finding| serde_json::to_string(finding).unwrap())
        .collect();
    write("findings.jsonl", lines.join("\n") + "\n")?;
    write(
        "summary.json",
        serde_json::to_string_pretty(&summary).unwrap(),
    )?;
    write("summary.md", markdown(&plan, &report, findings.len()))?;
    println!(
        "{} programs, {} without a verdict, {} differences in {} groups {outcomes:?}, {:.0} s: {}",
        plan.len(),
        failures.len(),
        findings.len(),
        report.len(),
        started.elapsed().as_secs_f64(),
        o.out.join("summary.md").display()
    );
    Ok(if findings.is_empty() && failures.is_empty() {
        0
    } else {
        1
    })
}

fn only(plan: &Plan, index: usize, options: &Options) -> Result<u8, String> {
    if index >= plan.len() {
        return Err(format!("the run has {} programs", plan.len()));
    }
    let sample = plan.sample(index);
    let mut oracle = Oracle {
        options,
        checker: None,
    };
    let firmware = oracle.check(&sample.source)?;
    let native = native(&sample.source);
    let outcome = outcome(&firmware, &native);
    println!("{}", sample.source);
    println!("{} {firmware:?}\n{native:?}", outcome.as_str());
    Ok(u8::from(outcome != Outcome::Match))
}

fn markdown(plan: &Plan, groups: &[Group], differences: usize) -> String {
    use std::fmt::Write;
    let position = |line: Option<u32>, column: Option<u32>| match (line, column) {
        (Some(line), Some(column)) => format!("{line}:{column}"),
        _ => "nowhere".into(),
    };
    let mut out = format!(
        "# Native diagnostics against the G1 firmware\n\nSeed {}, {} programs, {differences} differences in {} groups.\n",
        plan.seed,
        plan.len(),
        groups.len()
    );
    for group in groups {
        let _ = write!(
            out,
            "\n## {} × {}\n\nExample {}.",
            group.findings, group.group, group.example
        );
        if !group.labels.is_empty() {
            let _ = write!(
                out,
                " In {}: {}.",
                group.labels.len(),
                group.labels.join(", ")
            );
        }
        out.push('\n');
        if let Some(r) = &group.reduced {
            let firmware = if r.firmware.accepted {
                "accepts".into()
            } else {
                format!(
                    "rejects at {}",
                    position(r.firmware.line, r.firmware.column)
                )
            };
            let native = match &r.native.first_error {
                None => "accepts".into(),
                Some(e) => format!("rejects at {}:{}: {}", e.line, e.column, e.message),
            };
            let _ = write!(
                out,
                "\n```\n{}\n```\n\nFirmware {firmware}{}. Native {native}.\n",
                r.source.trim_end(),
                if r.confirmed {
                    ""
                } else {
                    " (not confirmed on a new session)"
                }
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn findings_with_one_cause_share_a_group() {
        let firmware = Firmware {
            accepted: false,
            line: Some(3),
            column: Some(10),
        };
        let accepted = NativeResult {
            accepted: true,
            first_error: None,
            additional_errors: 0,
            warnings: 0,
        };
        let group = |source: &str| {
            assert_eq!(outcome(&firmware, &accepted), Outcome::MissedError);
            super::group(Outcome::MissedError, &firmware, &accepted, source)
        };
        let a = group("EXPORT A()\nBEGIN\n RETURN 2x;\nEND;\n");
        let b = group("EXPORT B()\nBEGIN\n RETURN 77y;\nEND;\n");
        assert_eq!(a, b);
        assert_eq!(a, "missed-error at RETURN | NUMBER");
        assert_eq!(
            message_shape("`SIN` takes 1 argument, 12 given"),
            "`…` takes # argument, # given"
        );
    }

    /// Accepts every text that still has the word `BUG`.
    struct HasBug;
    impl reduce::Test for HasBug {
        fn passes(&mut self, text: &str) -> Result<bool, String> {
            Ok(text.contains("BUG"))
        }
    }

    #[test]
    fn token_shrinking_keeps_the_spaces_between_words() {
        assert_eq!(
            reduce_tokens("EXPORT BUG(1,2) x".into(), &mut HasBug).unwrap(),
            " BUG "
        );
    }

    #[test]
    fn rejections_match_only_at_the_same_position() {
        let rejected = analyze_native("t", "EXPORT A()\nBEGIN\n RETURN (1;\nEND;\n");
        let error = rejected.first_error.clone().unwrap();
        let at = |line, column| Firmware {
            accepted: false,
            line: Some(line),
            column: Some(column),
        };
        assert_eq!(
            outcome(&at(error.line, error.column), &rejected),
            Outcome::Match
        );
        assert_eq!(
            outcome(&at(error.line, error.column + 1), &rejected),
            Outcome::LocationDiffers
        );
        let accepted = Firmware {
            accepted: true,
            line: None,
            column: None,
        };
        assert_eq!(outcome(&accepted, &rejected), Outcome::FalseRejection);
    }
}
