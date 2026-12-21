//! Where diagnostics are written.
//!
//! `PPL_DIAG_DIR` overrides the per-platform default:
//!
//! | Platform | Directory |
//! |---|---|
//! | macOS | `~/Library/Logs/hp-prime-emulator` (Console.app lists it) |
//! | Linux and other Unix | `$XDG_STATE_HOME/hp-prime-emulator`, else `~/.local/state/hp-prime-emulator` |
//! | Windows | `%LOCALAPPDATA%\hp-prime-emulator` |
//!
//! Log files go to `logs/`, crash reports to `crashes/`.

use std::env;
use std::ffi::OsString;
use std::path::PathBuf;

const APP: &str = "hp-prime-emulator";

fn non_empty(name: &str) -> Option<OsString> {
    env::var_os(name).filter(|v| !v.is_empty())
}

pub fn diag_dir() -> Option<PathBuf> {
    if let Some(dir) = non_empty("PPL_DIAG_DIR") {
        return Some(PathBuf::from(dir));
    }
    platform_dir()
}

#[cfg(target_os = "macos")]
fn platform_dir() -> Option<PathBuf> {
    non_empty("HOME").map(|home| PathBuf::from(home).join("Library/Logs").join(APP))
}

#[cfg(windows)]
fn platform_dir() -> Option<PathBuf> {
    non_empty("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join(APP))
}

#[cfg(all(not(target_os = "macos"), not(windows)))]
fn platform_dir() -> Option<PathBuf> {
    non_empty("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| non_empty("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .map(|dir| dir.join(APP))
}

pub fn logs_dir() -> Option<PathBuf> {
    diag_dir().map(|d| d.join("logs"))
}

pub fn crashes_dir() -> Option<PathBuf> {
    diag_dir().map(|d| d.join("crashes"))
}

/// Replaces the home directory prefix with `~`, for text that may be shared.
pub fn tilde(path: &std::path::Path) -> String {
    if let Some(home) = non_empty("HOME").or_else(|| non_empty("USERPROFILE")) {
        if let Ok(rest) = path.strip_prefix(&home) {
            return if rest.as_os_str().is_empty() {
                "~".into()
            } else {
                format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display())
            };
        }
    }
    path.display().to_string()
}

/// [`tilde`] applied to every occurrence of the home directory in `text`.
pub fn tilde_text(text: &str) -> String {
    match non_empty("HOME").or_else(|| non_empty("USERPROFILE")) {
        Some(home) => {
            let home = home.to_string_lossy();
            if home.len() > 1 {
                text.replace(home.as_ref(), "~")
            } else {
                text.to_owned()
            }
        }
        None => text.to_owned(),
    }
}

/// The newest crash reports, newest first.
pub fn recent_crash_reports(limit: usize) -> Vec<PathBuf> {
    let Some(dir) = crashes_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut reports: Vec<(std::time::SystemTime, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "txt"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    reports.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    reports.into_iter().take(limit).map(|(_, p)| p).collect()
}
