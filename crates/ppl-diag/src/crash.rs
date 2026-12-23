//! Crash reports.
//!
//! [`install`] adds a panic hook (keeping the previous one, which still
//! prints the panic to stderr). Each panic writes
//! `crashes/<process>-<utc>-<pid>.txt` under [`paths::diag_dir`] with the
//! build, platform, thread, message, location, a backtrace, the recent log
//! lines and every registered context section, then prints the report's path.
//! At most [`MAX_REPORTS`] reports are written per process, one per panic
//! location.
//!
//! Code that catches panics (`catch_unwind`) calls [`describe_caught`] to keep
//! the message *and* where it happened.

use std::any::Any;
use std::backtrace::Backtrace;
use std::cell::RefCell;
use std::fmt::Write as _;
use std::panic;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use crate::{build, paths, ring, time};

pub const MAX_REPORTS: usize = 5;

/// What the hook saw, kept for the panicking thread.
#[derive(Clone, Debug)]
pub struct PanicRecord {
    pub message: String,
    /// `file:line:column`
    pub location: Option<String>,
    pub thread: String,
    pub report: Option<PathBuf>,
}

impl PanicRecord {
    /// `message (at file:line:column)`
    pub fn describe(&self) -> String {
        match &self.location {
            Some(location) => format!("{} (at {location})", self.message),
            None => self.message.clone(),
        }
    }
}

thread_local! {
    static LAST: RefCell<Option<PanicRecord>> = const { RefCell::new(None) };
}

/// The most recent panic on this thread, when the hook is installed.
pub fn take_last_panic() -> Option<PanicRecord> {
    LAST.with(|last| last.borrow_mut().take())
}

/// The message of a caught panic payload.
pub fn payload_message(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "panic with a non-string payload".to_owned()
    }
}

/// A caught panic as `message (at file:line:column)`; just the message when
/// the hook is not installed (tests).
pub fn describe_caught(payload: &(dyn Any + Send)) -> String {
    match take_last_panic() {
        Some(record) => {
            let mut text = record.describe();
            if let Some(report) = &record.report {
                let _ = write!(text, "; crash report {}", paths::tilde(report));
            }
            text
        }
        None => payload_message(payload),
    }
}

/// The newest crash report that no earlier call returned, so the next
/// launch can point at a crash the user may not have noticed. Marks it as
/// reported (`crashes/.reported`).
pub fn take_unreported() -> Option<PathBuf> {
    let dir = paths::crashes_dir()?;
    let newest = paths::recent_crash_reports(1).into_iter().next()?;
    let written = newest.metadata().ok()?.modified().ok()?;
    let marker = dir.join(".reported");
    let reported = marker.metadata().and_then(|m| m.modified()).ok();
    if reported.is_some_and(|at| at >= written) {
        return None;
    }
    let name = newest.file_name()?.to_string_lossy().into_owned();
    std::fs::write(&marker, name + "\n").ok()?;
    Some(newest)
}

type Provider = Box<dyn Fn() -> String + Send + Sync>;

static PROVIDERS: Mutex<Vec<(&'static str, Provider)>> = Mutex::new(Vec::new());

/// Adds a section to every later crash report. The closure runs inside the
/// panic hook: it must not panic or block (use `try_lock`).
pub fn add_context(name: &'static str, provider: impl Fn() -> String + Send + Sync + 'static) {
    PROVIDERS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .push((name, Box::new(provider)));
}

static PROCESS: OnceLock<&'static str> = OnceLock::new();
static WRITTEN: AtomicUsize = AtomicUsize::new(0);
static LOCATIONS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Installs the hook once per process; later calls do nothing.
pub fn install(process: &'static str) {
    if PROCESS.set(process).is_err() {
        return;
    }
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic with a non-string payload".to_owned());
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
        let thread = std::thread::current()
            .name()
            .unwrap_or("<unnamed>")
            .to_owned();
        let mut record = PanicRecord {
            message,
            location,
            thread,
            report: None,
        };
        record.report = write_report(process, &record);
        LAST.with(|last| *last.borrow_mut() = Some(record.clone()));
        previous(info);
        if let Some(path) = &record.report {
            eprintln!("crash report: {}", path.display());
        }
    }));
}

fn first_at(location: &Option<String>) -> bool {
    let key = location.clone().unwrap_or_default();
    match LOCATIONS.try_lock() {
        Ok(mut seen) => {
            if seen.contains(&key) {
                false
            } else {
                seen.push(key);
                true
            }
        }
        Err(_) => true,
    }
}

fn write_report(process: &str, record: &PanicRecord) -> Option<PathBuf> {
    if !first_at(&record.location) || WRITTEN.fetch_add(1, Ordering::SeqCst) >= MAX_REPORTS {
        return None;
    }
    let dir = paths::crashes_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    let now = SystemTime::now();
    let path = dir.join(format!(
        "{process}-{}-{}.txt",
        time::stamp_compact(now),
        std::process::id()
    ));
    std::fs::write(&path, render(process, record, now)).ok()?;
    Some(path)
}

/// The report text (public so tests and the GUI can preview it).
pub fn render(process: &str, record: &PanicRecord, now: SystemTime) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "HP Prime emulator crash report");
    let _ = writeln!(out, "process: {process} (pid {})", std::process::id());
    let _ = writeln!(out, "time: {}", time::stamp_iso(now));
    let _ = writeln!(out, "build: {}", build::describe_current());
    let _ = writeln!(
        out,
        "platform: {} {}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let _ = writeln!(out, "thread: {}", record.thread);
    let _ = writeln!(out, "message: {}", record.message);
    let _ = writeln!(
        out,
        "location: {}",
        record.location.as_deref().unwrap_or("unknown")
    );
    let args: Vec<String> = std::env::args().collect();
    let _ = writeln!(out, "command: {}", paths::tilde_text(&args.join(" ")));
    if let Ok(providers) = PROVIDERS.try_lock() {
        for (name, provider) in providers.iter() {
            let _ = writeln!(out, "\n-- {name} --\n{}", provider().trim_end());
        }
    }
    let recent = ring::recent(100);
    if !recent.is_empty() {
        let _ = writeln!(out, "\n-- recent log --");
        for line in recent {
            let _ = writeln!(out, "{line}");
        }
    }
    let _ = writeln!(out, "\n-- backtrace --\n{}", Backtrace::force_capture());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_names_message_location_and_context() {
        let _ring = ring::TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        add_context("example", || "engine: Native".to_owned());
        ring::push("INFO example: before the panic");
        let record = PanicRecord {
            message: "index out of bounds".into(),
            location: Some("crates/ppl-gui/src/app.rs:10:5".into()),
            thread: "main".into(),
            report: None,
        };
        let text = render("ppl", &record, SystemTime::UNIX_EPOCH);
        assert!(text.contains("message: index out of bounds"), "{text}");
        assert!(text.contains("location: crates/ppl-gui/src/app.rs:10:5"));
        assert!(text.contains("-- example --\nengine: Native"));
        assert!(text.contains("INFO example: before the panic"));
        assert!(text.contains("-- backtrace --"));
        assert_eq!(
            record.describe(),
            "index out of bounds (at crates/ppl-gui/src/app.rs:10:5)"
        );
    }

    #[test]
    fn caught_panic_without_hook_keeps_its_message() {
        let payload = std::panic::catch_unwind(|| panic!("boom {}", 1)).unwrap_err();
        assert_eq!(describe_caught(payload.as_ref()), "boom 1");
    }

    /// The real hook, in a child process so this test binary keeps the
    /// default hook.
    #[test]
    fn installed_hook_writes_a_report_file() {
        if std::env::var_os("PPL_DIAG_CRASH_CHILD").is_some() {
            install("crash-child");
            let caught = std::panic::catch_unwind(|| panic!("child panic"));
            let text = describe_caught(caught.unwrap_err().as_ref());
            println!("CAUGHT {text}");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "crash::tests::installed_hook_writes_a_report_file",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("PPL_DIAG_CRASH_CHILD", "1")
            .env("PPL_DIAG_DIR", dir.path())
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stdout}\n{stderr}");
        // The compiler records source paths with the platform's separator.
        let stdout = stdout.replace('\\', "/");
        assert!(
            stdout.contains("CAUGHT child panic (at crates/ppl-diag/src/crash.rs:"),
            "{stdout}"
        );
        assert!(stderr.contains("crash report: "), "{stderr}");
        let reports: Vec<_> = std::fs::read_dir(dir.path().join("crashes"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(reports.len(), 1, "{reports:?}");
        let name = reports[0]
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(
            name.starts_with("crash-child-") && name.ends_with(".txt"),
            "{name}"
        );
        let text = std::fs::read_to_string(&reports[0]).unwrap();
        assert!(text.contains("message: child panic"), "{text}");
        assert!(text.contains("-- backtrace --"), "{text}");
    }
}
