//! One logging switch for every process: `PPL_LOG`.
//!
//! `PPL_LOG` takes `tracing` filter directives (`RUST_LOG` is used when
//! `PPL_LOG` is unset). A bare level such as `PPL_LOG=debug` applies to this
//! project's crates only and keeps other libraries at `warn`; any other value
//! is used as written (`PPL_LOG=debug,winit=info`).
//!
//! Sinks:
//! - stderr, compact, without timestamps (default level `warn`). Never
//!   stdout: the firmware helper's stdout carries its session protocol.
//! - the in-memory [`ring`](crate::ring) used by crash reports and the GUI's
//!   Diagnostics window (default level `info`);
//! - a file when [`Options::file`] is set (the GUI) or `PPL_LOG_FILE` names
//!   one (default level `info`). GUI files are
//!   `logs/<process>-<utc>-<pid>.log`; the newest [`Options::keep_files`]
//!   are kept.
//!
//! Records from libraries that use the `log` crate (eframe, egui, goblin)
//! arrive through the `tracing-log` bridge.

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer, fmt};

use crate::{paths, ring, time};

/// This project's crates, for bare-level `PPL_LOG` values.
pub const CRATES: &[&str] = &[
    // The `ppl` binary's own modules log as `ppl::…`.
    "ppl",
    "ppl_cli",
    "ppl_gui",
    "ppl_engine",
    "ppl_compat",
    "ppl_vm",
    "ppl_compiler",
    "ppl_syntax",
    "ppl_math",
    "ppl_graphics",
    "ppl_cas",
    "ppl_device",
    "ppl_programs",
    "ppl_diag",
    "prime_emulator",
];

const STDERR_DEFAULT: &str = "warn";
const RETAINED_DEFAULT: &str = "info";

#[derive(Clone, Debug)]
pub struct Options {
    /// Names the log file and identifies the process.
    pub process: &'static str,
    /// Write `logs/<process>-<utc>-<pid>.log` (the GUI).
    pub file: bool,
    /// Log files of this process to keep, oldest removed first.
    pub keep_files: usize,
}

impl Options {
    pub fn stderr_only(process: &'static str) -> Self {
        Self {
            process,
            file: false,
            keep_files: 10,
        }
    }

    pub fn with_file(process: &'static str) -> Self {
        Self {
            process,
            file: true,
            keep_files: 10,
        }
    }
}

/// The file this process logs to, if any.
pub fn current_file() -> Option<&'static Path> {
    crate::report::current_log_file()
}

/// The configured directives, `PPL_LOG` before `RUST_LOG`.
pub fn configured() -> Option<String> {
    crate::report::log_directives()
}

/// Expands a bare level to this project's crates.
pub fn expand(directives: &str) -> String {
    let trimmed = directives.trim();
    let bare = matches!(
        trimmed.to_ascii_lowercase().as_str(),
        "trace" | "debug" | "info" | "warn" | "error"
    );
    if bare {
        let mut out = String::from(STDERR_DEFAULT);
        for name in CRATES {
            out.push(',');
            out.push_str(name);
            out.push('=');
            out.push_str(trimmed);
        }
        out
    } else {
        trimmed.to_owned()
    }
}

fn filter(directives: &str) -> EnvFilter {
    EnvFilter::builder().parse_lossy(directives)
}

/// Installs the subscriber. Returns the log file, if one was opened. Safe to
/// call more than once: later calls do nothing.
pub fn init(options: Options) -> Option<PathBuf> {
    let configured = configured().map(|d| expand(&d));
    let stderr_directives = configured.clone().unwrap_or_else(|| STDERR_DEFAULT.into());
    let retained_directives = configured.unwrap_or_else(|| RETAINED_DEFAULT.into());

    let color = std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    let stderr = fmt::layer()
        .with_writer(std::io::stderr)
        .without_time()
        .with_ansi(color)
        .compact()
        .with_filter(filter(&stderr_directives));
    let ring_layer = fmt::layer()
        .with_writer(|| RingWriter(Vec::new()))
        .with_ansi(false)
        .compact()
        .with_filter(filter(&retained_directives));

    let file = open_file(&options);
    let file_layer = file.as_ref().and_then(|(path, handle)| {
        let handle = handle.try_clone().ok()?;
        let _ = crate::report::LOG_FILE.set(path.clone());
        Some(
            fmt::layer()
                .with_writer(Mutex::new(handle))
                .with_ansi(false)
                .with_thread_names(true)
                .with_filter(filter(&retained_directives)),
        )
    });

    let installed = tracing_subscriber::registry()
        .with(stderr)
        .with(ring_layer)
        .with(file_layer)
        .try_init()
        .is_ok();
    if !installed {
        return None;
    }
    let path = file.map(|(path, _)| path);
    if let Some(path) = &path {
        tracing::info!(
            target: "ppl_diag",
            process = options.process,
            build = %crate::build::describe_current(),
            "logging to {}",
            path.display()
        );
    }
    path
}

fn open_file(options: &Options) -> Option<(PathBuf, std::fs::File)> {
    let explicit = std::env::var_os("PPL_LOG_FILE").filter(|v| !v.is_empty());
    let path = match explicit {
        Some(path) => PathBuf::from(path),
        None if options.file => {
            let dir = paths::logs_dir()?;
            std::fs::create_dir_all(&dir).ok()?;
            let path = dir.join(format!(
                "{}-{}-{}.log",
                options.process,
                time::stamp_compact(SystemTime::now()),
                std::process::id()
            ));
            prune(&dir, options.process, options.keep_files.saturating_sub(1));
            path
        }
        None => return None,
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let handle = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok()?;
    Some((path, handle))
}

/// Keeps the newest `keep` log files of `process` in `dir`.
fn prune(dir: &Path, process: &str, keep: usize) {
    let prefix = format!("{process}-");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".log"))
        })
        .collect();
    files.sort();
    let excess = files.len().saturating_sub(keep);
    for old in files.into_iter().take(excess) {
        let _ = std::fs::remove_file(old);
    }
}

struct RingWriter(Vec<u8>);

impl Write for RingWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for RingWriter {
    fn drop(&mut self) {
        let text = String::from_utf8_lossy(&self.0);
        let text = text.trim_end();
        // The formatter has already stamped the line.
        if !text.is_empty() {
            ring::push(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_levels_cover_only_project_crates() {
        let expanded = expand("debug");
        assert!(expanded.starts_with("warn,"));
        assert!(expanded.contains("ppl_gui=debug"));
        assert!(expanded.contains("prime_emulator=debug"));
        assert_eq!(expand("debug,winit=info"), "debug,winit=info");
        assert_eq!(expand(" ppl_engine=trace "), "ppl_engine=trace");
    }

    #[test]
    fn pruning_keeps_the_newest_files_of_one_process() {
        let dir = tempfile::tempdir().unwrap();
        for stamp in ["20260101T000000Z", "20260102T000000Z", "20260103T000000Z"] {
            std::fs::write(dir.path().join(format!("ppl-gui-{stamp}-1.log")), "").unwrap();
        }
        std::fs::write(dir.path().join("other-20250101T000000Z-1.log"), "").unwrap();
        prune(dir.path(), "ppl-gui", 1);
        let mut left: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "other-20250101T000000Z-1.log",
                "ppl-gui-20260103T000000Z-1.log"
            ]
        );
    }
}
