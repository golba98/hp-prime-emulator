//! Helpers that keep test evidence visible.
//!
//! - [`require_env`] / [`skip`]: a test that cannot run says so. libtest
//!   hides the stderr of passing tests, so each skip is also appended to
//!   `$PPL_TEST_SKIP_LOG` when set (CI summarises that file).
//! - [`scaled`]: wall-clock bounds multiplied by `PPL_TEST_TIME_SCALE`
//!   (default 1) for slow or loaded machines.
//! - [`artifacts_dir`]: where a failing test leaves files (images, logs):
//!   `$PPL_TEST_ARTIFACTS_DIR/<name>`, else the temp directory.

use std::ffi::OsString;
use std::io::Write;
use std::panic::Location;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The variable's value, or `None` after reporting the skip.
#[track_caller]
pub fn require_env(var: &str) -> Option<OsString> {
    let value = std::env::var_os(var).filter(|v| !v.is_empty());
    if value.is_none() {
        skip_at(&format!("{var} is not set"), Location::caller());
    }
    value
}

/// Every variable's value, or `None` after reporting the missing ones.
#[track_caller]
pub fn require_envs(vars: &[&str]) -> Option<Vec<OsString>> {
    match env_values(vars) {
        Ok(values) => Some(values),
        Err(missing) => {
            skip_at(
                &format!("{} not set", missing.join(", ")),
                Location::caller(),
            );
            None
        }
    }
}

/// The variables' values, or the names of those unset or empty.
fn env_values<'a>(vars: &[&'a str]) -> Result<Vec<OsString>, Vec<&'a str>> {
    let mut values = Vec::with_capacity(vars.len());
    let mut missing = Vec::new();
    for var in vars {
        match std::env::var_os(var).filter(|v| !v.is_empty()) {
            Some(value) => values.push(value),
            None => missing.push(*var),
        }
    }
    if missing.is_empty() {
        Ok(values)
    } else {
        Err(missing)
    }
}

/// Reports that the calling test did not run, and why.
#[track_caller]
pub fn skip(reason: &str) {
    skip_at(reason, Location::caller());
}

fn skip_at(reason: &str, location: &Location<'_>) {
    let thread = std::thread::current();
    let test = thread.name().unwrap_or("<test>");
    let line = format!(
        "SKIP {test} ({}:{}): {}",
        location.file(),
        location.line(),
        reason.replace('\n', " ")
    );
    eprintln!("{line}");
    if let Some(log) = std::env::var_os("PPL_TEST_SKIP_LOG").filter(|v| !v.is_empty()) {
        let _ = append_line(Path::new(&log), &line);
    }
}

/// Appends `line` and its newline in one write: tests run in parallel
/// threads and processes, and separate writes would interleave records.
fn append_line(path: &Path, line: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    file.write_all(format!("{line}\n").as_bytes())
}

/// `PPL_TEST_TIME_SCALE`, at least 1.
pub fn time_scale() -> f64 {
    std::env::var("PPL_TEST_TIME_SCALE")
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= 1.0)
        .unwrap_or(1.0)
}

/// A wall-clock bound scaled for slow machines.
pub fn scaled(bound: Duration) -> Duration {
    bound.mul_f64(time_scale())
}

/// Where a failing test should leave its files. Not created here: whoever
/// writes the first file creates it, so passing tests leave nothing behind.
pub fn artifacts_dir(name: &str) -> PathBuf {
    let base = std::env::var_os("PPL_TEST_ARTIFACTS_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("ppl-test-artifacts"));
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    base.join(safe)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_never_shrinks_a_bound() {
        // The variable is unset in ordinary runs; the parser ignores junk.
        assert!(time_scale() >= 1.0);
        assert!(scaled(Duration::from_millis(10)) >= Duration::from_millis(10));
    }

    #[test]
    fn artifact_names_are_sanitised() {
        let dir = artifacts_dir("a/b c:d");
        assert!(dir.ends_with("a_b_c_d"), "{}", dir.display());
    }

    /// Through `env_values`, not `require_envs`: a real skip record here
    /// would land in the run's skip log as if a test had not run.
    #[test]
    fn missing_variables_are_reported_together() {
        assert_eq!(
            env_values(&[
                "PPL_DIAG_TEST_SURELY_UNSET_1",
                "PATH",
                "PPL_DIAG_TEST_SURELY_UNSET_2"
            ]),
            Err(vec![
                "PPL_DIAG_TEST_SURELY_UNSET_1",
                "PPL_DIAG_TEST_SURELY_UNSET_2"
            ])
        );
        assert_eq!(env_values(&["PATH"]).map(|v| v.len()), Ok(1));
    }

    #[test]
    fn records_appended_in_parallel_stay_whole_lines() {
        let path = std::env::temp_dir().join(format!(
            "ppl-diag-skip-log-{}-{:?}.log",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_file(&path);
        let threads: Vec<_> = (0..8)
            .map(|t| {
                let path = path.clone();
                std::thread::spawn(move || {
                    for i in 0..200 {
                        let line = format!("SKIP thread{t} (x.rs:{i}): needs {}", "V".repeat(i));
                        append_line(&path, &line).unwrap();
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 8 * 200);
        for line in lines {
            let (head, tail) = line.split_once(": needs ").expect(line);
            assert!(
                head.starts_with("SKIP thread") && !head[4..].contains("SKIP"),
                "{line}"
            );
            let i: usize = head
                .rsplit(':')
                .next()
                .unwrap()
                .trim_end_matches(')')
                .parse()
                .unwrap();
            assert_eq!(tail, "V".repeat(i), "{line}");
        }
    }
}
