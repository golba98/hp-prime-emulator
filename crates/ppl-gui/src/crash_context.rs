//! What the IDE was doing, for crash reports (`ppl_diag::crash`).
//!
//! The panic hook may run on any thread, including the UI thread while it
//! holds application state, so it never reads that state. Instead the UI
//! thread refreshes a small text snapshot at most twice a second, and the
//! hook reads the snapshot with `try_lock`.
use std::sync::Mutex;
use std::time::{Duration, Instant};

static SNAPSHOT: Mutex<String> = Mutex::new(String::new());
static REFRESHED: Mutex<Option<Instant>> = Mutex::new(None);

/// How often the snapshot is rebuilt.
const PERIOD: Duration = Duration::from_millis(500);
/// Native trace records kept in a report, and the length of each.
const TRACE_RECORDS: usize = 50;
const TRACE_RECORD_CHARS: usize = 300;

/// Registers the provider; once per process.
pub fn register() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        ppl_diag::crash::add_context("ide", || match SNAPSHOT.try_lock() {
            Ok(text) if !text.is_empty() => text.clone(),
            Ok(_) => "no snapshot yet".into(),
            Err(_) => "snapshot unavailable (being updated)".into(),
        });
    });
}

/// Rebuilds the snapshot when it is older than [`PERIOD`].
pub(crate) fn refresh(app: &crate::app::IdeDesktopApp) {
    {
        let Ok(mut last) = REFRESHED.try_lock() else {
            return;
        };
        if last.is_some_and(|at| at.elapsed() < PERIOD) {
            return;
        }
        *last = Some(Instant::now());
    }
    let text = describe(app);
    if let Ok(mut snapshot) = SNAPSHOT.try_lock() {
        *snapshot = text;
    }
}

fn describe(app: &crate::app::IdeDesktopApp) -> String {
    use std::fmt::Write as _;
    let state = &app.state;
    let mut text = String::new();
    let _ = writeln!(text, "presentation: {:?}", app.presentation);
    let _ = writeln!(
        text,
        "engine: choice {:?}, firmware backend {}, firmware session {:?}",
        state.engine_choice, state.firmware_backend, state.firmware_session
    );
    if let Some(notice) = &state.engine_notice {
        let _ = writeln!(text, "engine notice: {notice}");
    }
    // The file's name only: reports may be attached to public issues.
    let file = app.editor.active_tab().map(|tab| {
        tab.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| tab.title.clone())
    });
    let _ = writeln!(text, "active file: {}", file.as_deref().unwrap_or("(none)"));
    let _ = writeln!(text, "status: {}", state.status_message);
    if let Some(automation) = &app.automation {
        let _ = writeln!(
            text,
            "automation: step {} of {}",
            automation.next,
            automation.steps.len()
        );
    }
    let _ = writeln!(text, "native view: {:?}", state.native.view);
    let trace = &state.native.trace;
    if !trace.is_empty() {
        let _ = writeln!(
            text,
            "native trace (last {} of {}):",
            trace.len().min(TRACE_RECORDS),
            trace.len()
        );
        for record in trace.iter().skip(trace.len().saturating_sub(TRACE_RECORDS)) {
            let line = record.to_string();
            let mut cut: String = line.chars().take(TRACE_RECORD_CHARS).collect();
            if cut.len() < line.len() {
                cut.push('…');
            }
            let _ = writeln!(text, "  {cut}");
        }
    }
    text
}
