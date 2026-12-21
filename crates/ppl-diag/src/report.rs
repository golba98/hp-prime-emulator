//! Where diagnostics are, for `ppl doctor`, bug reports and the IDE's
//! Diagnostics window. Always compiled, with or without the `logging`
//! feature.
use crate::paths;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Set by `log::init` when the process logs to a file.
pub(crate) static LOG_FILE: OnceLock<PathBuf> = OnceLock::new();

/// The file this process logs to, if any.
pub fn current_log_file() -> Option<&'static Path> {
    LOG_FILE.get().map(PathBuf::as_path)
}

/// The configured log directives, `PPL_LOG` before `RUST_LOG`.
pub fn log_directives() -> Option<String> {
    ["PPL_LOG", "RUST_LOG"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|v| !v.trim().is_empty()))
}

/// Name and value pairs: the log and crash-report folders, this process's
/// log file, `PPL_LOG`, and the newest crash reports. Home is shown as `~`.
pub fn diagnostics_lines() -> Vec<(String, String)> {
    let dir = |p: Option<PathBuf>| {
        p.map(|p| paths::tilde(&p))
            .unwrap_or_else(|| "unavailable (no home directory)".into())
    };
    let mut lines = vec![
        ("logs".to_owned(), dir(paths::logs_dir())),
        ("crash reports".to_owned(), dir(paths::crashes_dir())),
    ];
    if let Some(file) = current_log_file() {
        lines.push(("this process logs to".into(), paths::tilde(file)));
    }
    lines.push((
        "PPL_LOG".into(),
        log_directives().unwrap_or_else(|| "unset (warnings only)".into()),
    ));
    let crashes = paths::recent_crash_reports(3);
    if !crashes.is_empty() {
        lines.push((
            "recent crashes".into(),
            crashes
                .iter()
                .map(|p| paths::tilde(p))
                .collect::<Vec<_>>()
                .join(", "),
        ));
    }
    lines
}
