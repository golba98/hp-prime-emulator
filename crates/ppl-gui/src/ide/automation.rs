//! Opt-in IDE automation for headless/Xvfb GUI workflow tests.
//!
//! Activated only when the `PPL_IDE_AUTOMATION` environment variable points
//! to a JSON script file. The script drives the *production* action paths
//! (the same `IdeAction` handlers the UI uses), with file paths injected so
//! native file pickers are bypassed. On `exit` the IDE dumps its observable
//! state as JSON for external assertions, then closes the window.
//!
//! This exists for the same reason as `--exit-after` on the standalone
//! window: honest, scripted smoke tests of the real event loop.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::app::IdeDesktopApp;
use crate::ide::IdeAction;

#[derive(Debug, Clone)]
pub enum AutoStep {
    /// Open Help → Diagnostics.
    OpenDiagnostics,
    /// Create a new program tab named NAME.
    NewProgram(String),
    /// Open a file directly (no native picker).
    OpenFile(PathBuf),
    /// Overwrite the active editor buffer.
    SetContent(String),
    /// Save the active tab; a path overrides the picker.
    Save(Option<PathBuf>),
    /// Save the active tab to a specific path (Save As).
    SaveAs(PathBuf),
    /// Close the active tab.
    CloseTab,
    Run,
    /// Read-only emulator / physical calculator screen capture.
    CompareScreens,
    /// Compile · F7: native analysis plus the configured firmware Check.
    Check,
    /// Wait until no Check (fresh checker, native compile, or firmware
    /// session request) is pending, with a timeout in ms.
    WaitCheck(u64),
    Debug,
    Stop,
    Restart,
    Continue,
    StepInto,
    StepOver,
    StepOut,
    Breakpoint(usize),
    DebugFrame(usize),
    /// Type text into the VM key queue (for INPUT dialogs).
    SendKeys(String),
    /// Press one HP keycode.
    PressKey(i64),
    /// Run with an explicit entry point and/or comma-separated arguments.
    RunConfig {
        entry: Option<String>,
        args: String,
    },
    /// Wait until the VM is idle (finished/failed) with a timeout in ms.
    WaitIdle(u64),
    WaitModelResult(String, u64),
    WaitDialog(String, u64),
    /// Wait until the debugger is paused, with a timeout in ms.
    WaitPaused(u64),
    /// Wait until the live firmware reports the program running (entered
    /// its body and not yet returned), with a timeout in ms.
    WaitRunning(u64),
    /// Save the emulated screen to a PNG.
    Screenshot(PathBuf),
    /// Give the code editor keyboard focus.
    FocusEditor,
    ClickCalculator,
    ClickCalculatorKey(i64),
    /// Click the currently visible production widget, using its rendered bounds.
    ClickUiControl(String),
    Snapshot(PathBuf),
    Detach,
    NativeTool(String),
    NativeApp(String),
    NativeObject {
        kind: String,
        name: String,
        content: String,
    },
    NativeCas(String),
    NativeHome,
    NativeCatalog,
    IdeSettings,
    ResearchDiagnostics(String),
    ResearchRun(String),
    /// Type text into the focused widget as real keyboard input: `\n`
    /// becomes Enter and `\t` becomes Tab.
    Type(String),
    /// Deliver a real desktop clipboard paste event without rewriting newlines.
    Paste(String),
    /// Press one key with modifiers (`key` uses egui key names, e.g. "Tab").
    Key {
        key: egui::Key,
        shift: bool,
        command: bool,
    },
    /// Move the cursor to a 1-based line/column.
    Goto(usize, usize),
    /// Select a char range in the active editor.
    Select(usize, usize),
    /// Set the editor font size.
    FontSize(f32),
    /// Resize the window (logical points).
    Resize(f32, f32),
    /// Do nothing for the given milliseconds (lets layout settle).
    WaitMs(u64),
    /// Capture the rendered window to a PNG.
    WindowScreenshot(PathBuf),
    /// Capture the detached calculator window to a PNG.
    CalculatorWindowScreenshot(PathBuf),
    /// Move the calculator into its own window (`true`) or back to the dock.
    DetachCalculator(bool),
    /// Move the pointer (window points) and optionally click a button there.
    Pointer {
        pos: egui::Pos2,
        button: Option<egui::PointerButton>,
    },
    /// Activate the editor tab at this index.
    SelectTab(usize),
    /// Show a bottom dock tab: "output", "problems", "variables", "callstack".
    Dock(String),
    /// Record the observable state under a label; every snapshot is
    /// included in the final dump.
    StateSnapshot(String),
    /// Dump state JSON to the dump path and close the window.
    Exit,
    Layout(String),
    CalculatorMode(String),
    Backend(bool),
    MaxSteps(u64),
    /// Press and release one calculator key (HP physical code 0-50) through
    /// the same path as the on-screen keypad (firmware or native backend).
    CalcKey(i64),
    /// One firmware touch sample (1 down, 2 move, 8 up), as the mouse sends.
    CalcTouch {
        status: u32,
        x: u16,
        y: u16,
    },
    FirmwareStart,
    FirmwarePowerOff,
    FirmwareShutDown,
    /// Kill the firmware helper outright (a battery pull; crash tests).
    KillHelper,
    /// Reset the calculator's memory (as if the dialog was confirmed).
    FirmwareReset,
    FirmwareRestart,
    /// Import the active tab into the firmware calculator under its name.
    Import,
    /// Wait until the firmware session state's label starts with this
    /// (case-insensitive, e.g. "ready", "unavailable"), with a timeout in ms.
    WaitSession(String, u64),
    WaitEnvironment(u64),
    WaitLiveSave(u64),
    /// Wait until the firmware LCD below the status bar has not changed for
    /// `quiet` ms, with a timeout in ms.
    WaitLcdSettled {
        quiet: u64,
        timeout: u64,
    },
    /// Click the LCD with the mouse at a firmware pixel (real pointer path:
    /// projection, touch down, minimum tap, release).
    ClickLcd(u16, u16),
    /// A real pointer drag held across successive rendered frames.
    DragLcd(u16, u16, u16, u16),
    /// Wait until no firmware session request (Run, Check, Import) is
    /// unanswered, with a timeout in ms.
    WaitFirmware(u64),
    /// Give the calculator the keyboard, as clicking it does, without a tap.
    CalcFocus,
    /// One calculator key transition (HP physical code), for long presses.
    CalcKeyTransition(i64, bool),
}

/// LCD rows above this are the firmware status bar (clock, battery), which
/// host time and power status change on their own.
const STATUS_BAR_ROWS: usize = 20;

#[derive(serde::Serialize)]
struct ScreenshotResult {
    step: usize,
    kind: &'static str,
    path: PathBuf,
    error: Option<String>,
}

pub struct Automation {
    pub steps: Vec<AutoStep>,
    pub next: usize,
    pub dump_path: PathBuf,
    wait_deadline: Option<Instant>,
    dumped: bool,
    /// Input to inject at the start of the next frame.
    pending_events: Vec<egui::Event>,
    pending_pointer_release: Option<egui::Pos2>,
    pending_drag: std::collections::VecDeque<Vec<egui::Event>>,
    /// Window screenshot requested and not yet delivered.
    pending_screenshot: Option<PathBuf>,
    /// When a requested capture is given up (immediate viewports cannot be
    /// captured by eframe's glow backend).
    screenshot_deadline: Option<std::time::Instant>,
    /// Sizes and scale observed at each window screenshot, for the dump.
    captures: Vec<serde_json::Value>,
    screenshots: Vec<ScreenshotResult>,
    screenshot_failure: Arc<Mutex<Option<String>>>,
    last_pump_frame: Option<u64>,
    /// Labelled intermediate states (`snapshot` steps), for the dump.
    snapshots: Vec<serde_json::Value>,
    /// The LCD below the status bar at the last change, and when.
    lcd_watch: Option<(Vec<u32>, Instant)>,
    /// Indices of wait steps that timed out, for the dump.
    timeouts: Vec<usize>,
    /// Each timeout in full: step, kind, waited and unfocused time, and the
    /// window screenshot taken then.
    timeout_details: Vec<serde_json::Value>,
    /// Stop at the first timed-out wait, and make `ppl gui` exit 1
    /// (`"strict": true` in the script, or `PPL_IDE_AUTOMATION_STRICT=1`).
    pub strict: bool,
    /// Why a strict run failed; read by `launch_ide_with` after the window
    /// closes.
    failure: Arc<Mutex<Option<AutomationFailure>>>,
    /// Since when the window has been unfocused (the script pauses then).
    unfocused_since: Option<Instant>,
    /// Unfocused time during the current wait step.
    wait_unfocused: Duration,
    /// The pending screenshot is a timeout's: its failure is noted, not fatal.
    pending_best_effort: bool,
    /// When the script started: snapshots are timed from here.
    started: Instant,
}

/// A script that cannot be used, or a strict run that failed. `ppl gui`
/// exits with `exit_code`: 2 for the script, 1 for a timed-out wait.
#[derive(Debug, Clone)]
pub struct AutomationFailure {
    pub exit_code: u8,
    pub message: String,
}
impl std::fmt::Display for AutomationFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for AutomationFailure {}

/// The variant name of a step, for messages and the dump.
fn step_kind(step: &AutoStep) -> String {
    let debug = format!("{step:?}");
    debug
        .split(|c: char| !c.is_alphanumeric())
        .next()
        .unwrap_or_default()
        .to_owned()
}

impl Automation {
    /// Loads the automation script named by `PPL_IDE_AUTOMATION`. A script
    /// that cannot be read or has an unknown step or key is an error (exit
    /// code 2), never a silently shorter script.
    pub fn from_env() -> Result<Option<Self>, AutomationFailure> {
        let Some(path) = std::env::var_os("PPL_IDE_AUTOMATION") else {
            return Ok(None);
        };
        let path = PathBuf::from(path);
        let invalid = |message: String| AutomationFailure {
            exit_code: 2,
            message: format!("automation script {}: {message}", path.display()),
        };
        let content = std::fs::read_to_string(&path).map_err(|e| invalid(e.to_string()))?;
        let json: serde_json::Value =
            serde_json::from_str(&content).map_err(|e| invalid(format!("not JSON: {e}")))?;
        let mut automation = Self::parse(&json).map_err(invalid)?;
        if std::env::var_os("PPL_IDE_AUTOMATION_STRICT").is_some_and(|v| v == "1") {
            automation.strict = true;
        }
        tracing::info!(
            script = %path.display(),
            steps = automation.steps.len(),
            strict = automation.strict,
            "automation script loaded"
        );
        Ok(Some(automation))
    }

    /// A script with these steps, run leniently.
    pub fn new(steps: Vec<AutoStep>, dump_path: PathBuf) -> Self {
        Self {
            steps,
            next: 0,
            dump_path,
            wait_deadline: None,
            dumped: false,
            pending_events: Vec::new(),
            pending_pointer_release: None,
            pending_drag: Default::default(),
            pending_screenshot: None,
            screenshot_deadline: None,
            captures: Vec::new(),
            screenshots: Vec::new(),
            screenshot_failure: Arc::default(),
            last_pump_frame: None,
            snapshots: Vec::new(),
            lcd_watch: None,
            timeouts: Vec::new(),
            timeout_details: Vec::new(),
            strict: false,
            failure: Arc::default(),
            unfocused_since: None,
            wait_unfocused: Duration::ZERO,
            pending_best_effort: false,
            started: Instant::now(),
        }
    }

    /// Parses a script (`{"dump": …, "strict": …, "steps": […]}`).
    pub fn parse(json: &serde_json::Value) -> Result<Self, String> {
        let dump_path = json
            .get("dump")
            .and_then(|v| v.as_str())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp/ppl-ide-automation-dump.json"));
        let strict = json
            .get("strict")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let mut steps = Vec::new();
        let arr = json
            .get("steps")
            .and_then(|v| v.as_array())
            .ok_or("the script has no `steps` array")?;
        {
            for (index, s) in arr.iter().enumerate() {
                let ty = s.get("step").and_then(|v| v.as_str()).unwrap_or("");
                let get_str = |k: &str| {
                    s.get(k)
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string()
                };
                let get_path = |k: &str| s.get(k).and_then(|v| v.as_str()).map(PathBuf::from);
                let get_ms = |k: &str| s.get(k).and_then(|v| v.as_u64()).unwrap_or(5000);
                steps.push(match ty {
                    "new_program" => AutoStep::NewProgram(get_str("name")),
                    "open" => AutoStep::OpenFile(get_path("path").unwrap_or_default()),
                    "set_content" => AutoStep::SetContent(get_str("content")),
                    "save" => AutoStep::Save(get_path("path")),
                    "save_as" => AutoStep::SaveAs(get_path("path").unwrap_or_default()),
                    "close_tab" => AutoStep::CloseTab,
                    "run" => AutoStep::Run,
                    "max_steps" => AutoStep::MaxSteps(
                        s.get("limit").and_then(|v| v.as_u64()).unwrap_or(1_000_000),
                    ),
                    "compare_screens" => AutoStep::CompareScreens,
                    "check" => AutoStep::Check,
                    "snapshot" if s.get("label").is_some() => {
                        AutoStep::StateSnapshot(get_str("label"))
                    }
                    "wait_check" => AutoStep::WaitCheck(get_ms("timeout_ms")),
                    "debug" => AutoStep::Debug,
                    "stop" => AutoStep::Stop,
                    "restart" => AutoStep::Restart,
                    "continue" => AutoStep::Continue,
                    "step_into" => AutoStep::StepInto,
                    "step_over" => AutoStep::StepOver,
                    "step_out" => AutoStep::StepOut,
                    "debug_frame" => AutoStep::DebugFrame(
                        s.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                    ),
                    "breakpoint" => AutoStep::Breakpoint(
                        s.get("line").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                    ),
                    "send_keys" => AutoStep::SendKeys(get_str("keys")),
                    "press_key" => {
                        AutoStep::PressKey(s.get("code").and_then(|v| v.as_i64()).unwrap_or(0))
                    }
                    "run_config" => AutoStep::RunConfig {
                        entry: s.get("entry").and_then(|v| v.as_str()).map(String::from),
                        args: get_str("args"),
                    },
                    "wait_dialog" => AutoStep::WaitDialog(get_str("kind"), get_ms("timeout_ms")),
                    "wait_model_result" => {
                        AutoStep::WaitModelResult(get_str("model"), get_ms("timeout_ms"))
                    }
                    "wait_idle" => AutoStep::WaitIdle(get_ms("timeout_ms")),
                    "wait_paused" => AutoStep::WaitPaused(get_ms("timeout_ms")),
                    "wait_running" => AutoStep::WaitRunning(get_ms("timeout_ms")),
                    "screenshot" => AutoStep::Screenshot(get_path("path").unwrap_or_default()),
                    "focus_editor" => AutoStep::FocusEditor,
                    "click_calculator" | "focus_calculator" => AutoStep::ClickCalculator,
                    "click_calculator_key" => AutoStep::ClickCalculatorKey(
                        s.get("code").and_then(|v| v.as_i64()).unwrap_or(-1),
                    ),
                    "click_ui_control" => AutoStep::ClickUiControl(get_str("name")),
                    "snapshot" => AutoStep::Snapshot(get_path("path").unwrap_or_default()),
                    "detach" => AutoStep::Detach,
                    "native_tool" => AutoStep::NativeTool(get_str("name")),
                    "native_app" => AutoStep::NativeApp(get_str("name")),
                    "native_object" => AutoStep::NativeObject {
                        kind: get_str("kind"),
                        name: get_str("name"),
                        content: get_str("content"),
                    },
                    "native_cas" => AutoStep::NativeCas(get_str("expression")),
                    "native_home" => AutoStep::NativeHome,
                    "native_catalog" => AutoStep::NativeCatalog,
                    "ide_settings" => AutoStep::IdeSettings,
                    "research_diagnostics" => AutoStep::ResearchDiagnostics(get_str("build_root")),
                    "research_run" => AutoStep::ResearchRun(get_str("case")),
                    "type" => AutoStep::Type(get_str("text")),
                    "paste" => AutoStep::Paste(get_str("text")),
                    "key" => match egui::Key::from_name(&get_str("key")) {
                        Some(key) => AutoStep::Key {
                            key,
                            shift: s.get("shift").and_then(|v| v.as_bool()).unwrap_or(false),
                            command: s.get("command").and_then(|v| v.as_bool()).unwrap_or(false),
                        },
                        None => {
                            return Err(format!("step {index}: unknown key `{}`", get_str("key")));
                        }
                    },
                    "goto" => AutoStep::Goto(
                        s.get("line").and_then(|v| v.as_u64()).unwrap_or(1) as usize,
                        s.get("col").and_then(|v| v.as_u64()).unwrap_or(1) as usize,
                    ),
                    "select" => AutoStep::Select(
                        s.get("start").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                        s.get("end").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                    ),
                    "font_size" => AutoStep::FontSize(
                        s.get("size").and_then(|v| v.as_f64()).unwrap_or(14.0) as f32,
                    ),
                    "resize" => AutoStep::Resize(
                        s.get("width").and_then(|v| v.as_f64()).unwrap_or(1280.0) as f32,
                        s.get("height").and_then(|v| v.as_f64()).unwrap_or(800.0) as f32,
                    ),
                    "wait_ms" => AutoStep::WaitMs(get_ms("ms")),
                    "select_tab" => AutoStep::SelectTab(
                        s.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                    ),
                    "dock" => AutoStep::Dock(get_str("tab")),
                    "window_screenshot" if get_str("viewport") == "calculator" => {
                        AutoStep::CalculatorWindowScreenshot(get_path("path").unwrap_or_default())
                    }
                    "pointer" => AutoStep::Pointer {
                        pos: egui::pos2(
                            s.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                            s.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                        ),
                        button: match get_str("button").as_str() {
                            "primary" => Some(egui::PointerButton::Primary),
                            "secondary" => Some(egui::PointerButton::Secondary),
                            _ => None,
                        },
                    },
                    "detach_calculator" => AutoStep::DetachCalculator(
                        s.get("detach").and_then(|v| v.as_bool()).unwrap_or(true),
                    ),
                    "window_screenshot" => {
                        AutoStep::WindowScreenshot(get_path("path").unwrap_or_default())
                    }
                    // Several scripts end with `quit`; the end of a script
                    // closes the window as `exit` does.
                    "exit" | "quit" => AutoStep::Exit,
                    "layout" => AutoStep::Layout(get_str("mode")),
                    "calculator_mode" => AutoStep::CalculatorMode(get_str("mode")),
                    "backend" => AutoStep::Backend(get_str("engine") == "firmware"),
                    "calc_key" => {
                        AutoStep::CalcKey(s.get("code").and_then(|v| v.as_i64()).unwrap_or(-1))
                    }
                    "calc_touch" => AutoStep::CalcTouch {
                        status: s.get("status").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                        x: s.get("x").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
                        y: s.get("y").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
                    },
                    // Several keys, each followed by `gap_ms` (default 150).
                    "calc_keys" => {
                        let gap = s.get("gap_ms").and_then(|v| v.as_u64()).unwrap_or(150);
                        for code in s
                            .get("codes")
                            .and_then(|v| v.as_array())
                            .into_iter()
                            .flatten()
                            .filter_map(|c| c.as_i64())
                        {
                            steps.push(AutoStep::CalcKey(code));
                            steps.push(AutoStep::WaitMs(gap));
                        }
                        continue;
                    }
                    // Press, hold for `ms`, release: a long press.
                    "calc_key_hold" => {
                        let code = s.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
                        steps.push(AutoStep::CalcKeyTransition(code, true));
                        steps.push(AutoStep::WaitMs(get_ms("ms")));
                        steps.push(AutoStep::CalcKeyTransition(code, false));
                        continue;
                    }
                    "wait_firmware" => AutoStep::WaitFirmware(get_ms("timeout_ms")),
                    "calc_focus" => AutoStep::CalcFocus,
                    "firmware_start" => AutoStep::FirmwareStart,
                    "firmware_power_off" => AutoStep::FirmwarePowerOff,
                    "firmware_shut_down" => AutoStep::FirmwareShutDown,
                    "kill_helper" => AutoStep::KillHelper,
                    "firmware_reset" => AutoStep::FirmwareReset,
                    "firmware_restart" => AutoStep::FirmwareRestart,
                    "import" => AutoStep::Import,
                    "wait_live_save" => AutoStep::WaitLiveSave(get_ms("timeout_ms")),
                    "wait_environment" => AutoStep::WaitEnvironment(get_ms("timeout_ms")),
                    "wait_session" => AutoStep::WaitSession(get_str("state"), get_ms("timeout_ms")),
                    "wait_lcd_settled" => AutoStep::WaitLcdSettled {
                        quiet: s.get("quiet_ms").and_then(|v| v.as_u64()).unwrap_or(800),
                        timeout: get_ms("timeout_ms"),
                    },
                    "drag_lcd" => AutoStep::DragLcd(
                        s.get("from_x").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
                        s.get("from_y").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
                        s.get("to_x").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
                        s.get("to_y").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
                    ),
                    "click_lcd" => AutoStep::ClickLcd(
                        s.get("x").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
                        s.get("y").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
                    ),
                    "open_diagnostics" => AutoStep::OpenDiagnostics,
                    "" => return Err(format!("step {index} has no `step` name")),
                    other => return Err(format!("step {index}: unknown step `{other}`")),
                });
            }
        }
        let mut automation = Self::new(steps, dump_path);
        automation.strict = strict;
        Ok(automation)
    }
    /// Why a strict run failed, once the window has closed.
    pub(crate) fn failure(&self) -> Arc<Mutex<Option<AutomationFailure>>> {
        self.failure.clone()
    }
    pub(crate) fn screenshot_failure(&self) -> Arc<Mutex<Option<String>>> {
        self.screenshot_failure.clone()
    }

    pub(crate) fn record_screenshot(
        &mut self,
        step: usize,
        kind: &'static str,
        path: PathBuf,
        result: Result<(), String>,
    ) {
        let error = result.err();
        if let Some(error) = &error {
            self.screenshot_failure
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get_or_insert_with(|| {
                    format!(
                        "Automation screenshot step {step} ({}) failed: {error}",
                        path.display()
                    )
                });
        }
        self.screenshots.push(ScreenshotResult {
            step,
            kind,
            path,
            error,
        });
    }

    fn record_lcd_screenshot(
        &mut self,
        app: &mut IdeDesktopApp,
        kind: &'static str,
        path: PathBuf,
        result: Result<(), String>,
    ) {
        app.state.status_message = match &result {
            Ok(()) => format!("Screenshot saved to {}", path.display()),
            Err(error) => format!("Screenshot failed: {error}"),
        };
        self.record_screenshot(self.next - 1, kind, path, result);
    }
    /// The firmware LCD below the status bar has not changed for `quiet`.
    fn lcd_quiet(&mut self, app: &IdeDesktopApp, quiet: Duration) -> bool {
        let Some(frame) = app
            .firmware
            .as_ref()
            .and_then(|f| f.latest.lock().unwrap_or_else(|e| e.into_inner()).clone())
        else {
            return false;
        };
        let body = &frame.pixels[STATUS_BAR_ROWS * 320..];
        match &self.lcd_watch {
            Some((last, since)) if last.as_slice() == body => since.elapsed() >= quiet,
            _ => {
                self.lcd_watch = Some((body.to_vec(), Instant::now()));
                false
            }
        }
    }

    /// Runs at most one non-waiting step per frame.
    pub fn pump(&mut self, app: &mut IdeDesktopApp, ctx: &egui::Context) {
        // egui may repeat layout passes within one frame. Advancing once per
        // pass can merge independent scripted key presses into one input
        // batch, violating the recorder's one-action-per-frame contract.
        let frame = ctx.cumulative_frame_nr();
        if self.last_pump_frame == Some(frame) {
            return;
        }
        self.last_pump_frame = Some(frame);
        if self
            .screenshots
            .last()
            .is_some_and(|capture| capture.error.is_some())
        {
            self.finish(app, ctx);
            return;
        }
        if !self.pending_drag.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(16));
            return;
        }
        if app.lcd_capture_pending() {
            ctx.request_repaint_after(Duration::from_millis(16));
            return;
        }
        loop {
            if let Some(path) = self.pending_screenshot.clone() {
                // Wait for the frame capture requested by WindowScreenshot
                // (or by CalculatorWindowScreenshot, collected by its window).
                let image = ctx
                    .input(|i| {
                        i.events.iter().find_map(|e| match e {
                            egui::Event::Screenshot {
                                image, user_data, ..
                            } if user_data.data.is_none() => Some(image.clone()),
                            _ => None,
                        })
                    })
                    .or_else(|| app.calc_window_screenshot.take());
                if self.pending_best_effort {
                    let expired = self
                        .screenshot_deadline
                        .is_some_and(|d| std::time::Instant::now() >= d);
                    let result = match image {
                        Some(image) => save_color_image(&image, &path),
                        None if expired => Err("no frame capture arrived".into()),
                        None => {
                            ctx.request_repaint();
                            return;
                        }
                    };
                    if let Some(detail) = self.timeout_details.last_mut() {
                        match result {
                            Ok(()) => detail["screenshot"] = path.display().to_string().into(),
                            Err(error) => detail["screenshot_error"] = error.into(),
                        }
                    }
                    self.pending_screenshot = None;
                    self.pending_best_effort = false;
                    if self.failure.lock().is_ok_and(|f| f.is_some()) {
                        self.finish(app, ctx);
                        return;
                    }
                    continue;
                }
                match image {
                    Some(image) => {
                        let result = save_color_image(&image, &path);
                        let failed = result.is_err();
                        self.record_screenshot(self.next - 1, "window", path.clone(), result);
                        self.pending_screenshot = None;
                        if failed {
                            self.finish(app, ctx);
                            return;
                        }
                        let tab = app.editor.active_tab();
                        let cursor = tab.and_then(|t| {
                            egui::text_edit::TextEditState::load(
                                ctx,
                                crate::ide::editor::view::edit_id(t.id),
                            )?
                            .cursor
                            .char_range()
                            .map(|r| r.primary.index)
                        });
                        self.captures.push(serde_json::json!({
                            "path": path.display().to_string(),
                            "pixels": [image.size[0], image.size[1]],
                            "pixels_per_point": ctx.pixels_per_point(),
                            "screen_points": [ctx.screen_rect().width(), ctx.screen_rect().height()],
                            "cursor_char": cursor,
                            "layouts": tab.map(|t| t.doc.stats.layouts),
                            "analyses": tab.map(|t| t.doc.stats.analyses),
                            "visible_lines": app.editor.view.last_frame.as_ref().map(|f| {
                                [f.visible_lines.start, f.visible_lines.end]
                            }),
                        }));
                    }
                    None if self
                        .screenshot_deadline
                        .is_some_and(|d| std::time::Instant::now() >= d) =>
                    {
                        // eframe's glow renderer never captures a second
                        // (immediate) window; report it instead of waiting.
                        self.record_screenshot(
                            self.next - 1,
                            "window",
                            path.clone(),
                            Err("no frame capture arrived before the deadline".into()),
                        );
                        self.pending_screenshot = None;
                        self.finish(app, ctx);
                        return;
                    }
                    None => {
                        ctx.request_repaint();
                        return;
                    }
                }
            }
            if self.next >= self.steps.len() {
                // A terminal screenshot still owns its pending response.
                // Save it before the implicit end-of-script close.
                self.finish(app, ctx);
                return;
            }
            // Consume screenshot responses even after focus loss, but never
            // advance past keyboard input that could not be delivered.
            // A detached calculator window holding the keyboard is still this
            // application in front: its scripted steps do not need the IDE
            // window's own focus.
            let focused = ctx.input(|i| i.focused)
                || (app.calculator_windowed() && app.state.calc_input_focus);
            if !focused {
                self.unfocused_since.get_or_insert_with(Instant::now);
            } else if let Some(since) = self.unfocused_since.take() {
                // Only time inside a wait that already began counts.
                if self.wait_deadline.is_some() {
                    self.wait_unfocused += since.elapsed();
                }
            }
            if !focused || !self.pending_events.is_empty() {
                ctx.request_repaint_after(Duration::from_millis(50));
                return;
            }
            let step = self.steps[self.next].clone();
            if let AutoStep::WaitMs(ms) = step {
                let start = *self.wait_deadline.get_or_insert_with(Instant::now);
                if start.elapsed() >= Duration::from_millis(ms) {
                    self.wait_deadline = None;
                    self.wait_unfocused = Duration::ZERO;
                    self.next += 1;
                    continue;
                }
                ctx.request_repaint_after(Duration::from_millis(16));
                return;
            }
            match step {
                AutoStep::WaitIdle(_)
                | AutoStep::WaitModelResult(..)
                | AutoStep::WaitDialog(..)
                | AutoStep::WaitPaused(_)
                | AutoStep::WaitCheck(_)
                | AutoStep::WaitRunning(_)
                | AutoStep::WaitSession(..)
                | AutoStep::WaitEnvironment(_)
                | AutoStep::WaitLiveSave(_)
                | AutoStep::WaitFirmware(_)
                | AutoStep::WaitLcdSettled { .. } => {
                    let deadline = *self.wait_deadline.get_or_insert_with(Instant::now);
                    let (ms, done) = match &self.steps[self.next] {
                        AutoStep::WaitDialog(kind, ms) => (
                            *ms,
                            app.native_input_snapshot()["active_dialog"]["kind"].as_str()
                                == Some(kind),
                        ),
                        AutoStep::WaitModelResult(model, ms) => (
                            *ms,
                            !app.execution_busy()
                                && !app.native_tools.calculating()
                                && app.native_tools.memory.models.results.contains_key(model),
                        ),
                        AutoStep::WaitIdle(ms) => (
                            *ms,
                            !app.execution_busy() && !app.native_tools.calculating(),
                        ),
                        AutoStep::WaitPaused(ms) => (*ms, app.controller.paused()),
                        AutoStep::WaitCheck(ms) => (*ms, !app.check_pending()),
                        AutoStep::WaitRunning(ms) => (*ms, app.firmware_running()),
                        AutoStep::WaitSession(state, ms) => (
                            *ms,
                            app.state
                                .firmware_session
                                .label()
                                .to_ascii_lowercase()
                                .starts_with(&state.to_ascii_lowercase()),
                        ),
                        AutoStep::WaitLiveSave(ms) => (
                            *ms,
                            app.firmware_live_save_result.is_some()
                                && app.firmware_live_save.is_none(),
                        ),
                        AutoStep::WaitEnvironment(ms) => (
                            *ms,
                            app.firmware_alive()
                                && app.firmware_environment.initialized
                                && app.firmware_environment.pending.is_none(),
                        ),
                        AutoStep::WaitFirmware(ms) => (*ms, !app.firmware_requests_pending()),
                        AutoStep::WaitLcdSettled { quiet, timeout } => {
                            (*timeout, self.lcd_quiet(app, Duration::from_millis(*quiet)))
                        }
                        _ => unreachable!(),
                    };
                    if done {
                        tracing::debug!(
                            step = self.next,
                            kind = %step_kind(&self.steps[self.next]),
                            waited_ms = deadline.elapsed().as_millis() as u64,
                            "automation wait done"
                        );
                        self.wait_deadline = None;
                        self.wait_unfocused = Duration::ZERO;
                        self.lcd_watch = None;
                        self.next += 1;
                        continue;
                    }
                    if deadline.elapsed() > Duration::from_millis(ms) {
                        let waited = deadline.elapsed();
                        self.wait_timed_out(app, ctx, waited);
                        if self.dumped {
                            return;
                        }
                        continue;
                    }
                    ctx.request_repaint_after(Duration::from_millis(30));
                    return;
                }
                other => {
                    tracing::debug!(step = self.next, kind = %step_kind(&other), "automation step");
                    self.next += 1;
                    self.apply(app, other, ctx);
                    // Only one action step per frame so the UI can settle.
                    ctx.request_repaint();
                    return;
                }
            }
        }
    }

    /// Records a timed-out wait, asks for a window screenshot beside the
    /// dump, and in strict mode ends the script with exit code 1.
    fn wait_timed_out(&mut self, app: &mut IdeDesktopApp, ctx: &egui::Context, waited: Duration) {
        let step = self.next;
        let kind = step_kind(&self.steps[step]);
        let unfocused = self.wait_unfocused;
        let mut message = format!(
            "automation: wait step {step} ({kind}) timed out after {} ms",
            waited.as_millis()
        );
        if !unfocused.is_zero() {
            message.push_str(&format!(
                "; the window was unfocused for {} ms of it, and the script pauses while unfocused",
                unfocused.as_millis()
            ));
        }
        tracing::warn!("{message}");
        app.console.print_error(&message);
        self.timeouts.push(step);
        self.timeout_details.push(serde_json::json!({
            "step": step,
            "kind": kind,
            "waited_ms": waited.as_millis() as u64,
            "unfocused_ms": unfocused.as_millis() as u64,
        }));
        self.wait_deadline = None;
        self.wait_unfocused = Duration::ZERO;
        self.lcd_watch = None;
        self.next += 1;
        if self.strict {
            if let Ok(mut failure) = self.failure.lock() {
                failure.get_or_insert(AutomationFailure {
                    exit_code: 1,
                    message: format!("{message} (strict mode)"),
                });
            }
        }
        // Best effort: what the window showed when the wait gave up.
        let mut name = self
            .dump_path
            .file_name()
            .unwrap_or_default()
            .to_os_string();
        name.push(format!(".timeout-{step}.png"));
        self.pending_screenshot = Some(self.dump_path.with_file_name(name));
        self.pending_best_effort = true;
        self.screenshot_deadline = Some(Instant::now() + Duration::from_secs(3));
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
    }

    fn apply(&mut self, app: &mut IdeDesktopApp, step: AutoStep, ctx: &egui::Context) {
        match step {
            AutoStep::OpenDiagnostics => app.dialogs.diagnostics.open = true,
            AutoStep::MaxSteps(limit) => app.dialogs.max_steps_input = limit.to_string(),
            AutoStep::CompareScreens => app.handle_action(IdeAction::CompareScreens, ctx),
            AutoStep::NewProgram(name) => {
                app.dialogs.new_prog_name = name;
                app.handle_action(IdeAction::NewProgram, ctx);
            }
            AutoStep::OpenFile(path) => {
                app.handle_action(IdeAction::OpenFile(Some(path)), ctx);
            }
            AutoStep::SetContent(content) => {
                if let Some(tab) = app
                    .editor
                    .active_tab_mut()
                    .filter(|tab| tab.debug_source.is_none())
                {
                    tab.content = content;
                    tab.modified = true;
                    app.state.status_message = "Buffer content set".into();
                }
            }
            AutoStep::Save(path) => {
                if let Some(p) = path {
                    if let Some(tab) = app.editor.active_tab_mut() {
                        tab.path = Some(p);
                    }
                }
                app.handle_action(IdeAction::SaveActiveFile, ctx);
            }
            AutoStep::SaveAs(path) => {
                let _ = app.save_active_tab(Some(path));
            }
            AutoStep::CloseTab => {
                // Discard unsaved in automation mode: save first if modified.
                if app.editor.active_tab_modified() {
                    app.handle_action(IdeAction::SaveActiveFile, ctx);
                }
                app.editor.close_tab(app.editor.active_tab_index);
            }
            AutoStep::Run => app.handle_action(IdeAction::RunProgram, ctx),
            AutoStep::Check => app.handle_action(IdeAction::CheckSyntax, ctx),
            AutoStep::Debug => app.handle_action(IdeAction::StartDebugging, ctx),
            AutoStep::Stop => app.handle_action(IdeAction::StopProgram, ctx),
            AutoStep::Restart => app.handle_action(IdeAction::RestartProgram, ctx),
            AutoStep::Continue => app.handle_action(IdeAction::ContinueExecution, ctx),
            AutoStep::StepInto => app.handle_action(IdeAction::StepInto, ctx),
            AutoStep::StepOver => app.handle_action(IdeAction::StepOver, ctx),
            AutoStep::StepOut => app.handle_action(IdeAction::StepOut, ctx),
            AutoStep::DebugFrame(index) => {
                app.handle_action(IdeAction::SelectDebugFrame(index), ctx)
            }
            AutoStep::Breakpoint(line) => {
                app.handle_action(IdeAction::ToggleBreakpoint(line), ctx);
            }
            AutoStep::SendKeys(text) => {
                for ch in text.chars() {
                    app.controller
                        .shared
                        .push_key_press(crate::dialog::KeyPress {
                            code: None,
                            ch: Some(ch),
                        });
                }
            }
            AutoStep::PressKey(code) => {
                app.controller.shared.push_key(code);
            }
            AutoStep::RunConfig { entry, args } => {
                if let Some(tab) = app.editor.active_tab_mut() {
                    tab.run_entry = entry;
                    tab.run_args = args;
                }
                app.handle_action(IdeAction::RunProgram, ctx);
            }
            AutoStep::WaitIdle(_)
            | AutoStep::WaitModelResult(..)
            | AutoStep::WaitDialog(..)
            | AutoStep::WaitPaused(_)
            | AutoStep::WaitCheck(_)
            | AutoStep::WaitRunning(_)
            | AutoStep::WaitSession(..)
            | AutoStep::WaitEnvironment(_)
            | AutoStep::WaitLiveSave(_)
            | AutoStep::WaitFirmware(_)
            | AutoStep::WaitLcdSettled { .. } => {
                unreachable!("handled in pump")
            }
            AutoStep::CalcKeyTransition(code, down) => {
                app.state.set_key_down(code, down);
                if app.state.firmware_backend {
                    app.send_calc_transition(code, down);
                } else {
                    app.controller.shared.set_key_down(code, down);
                    if down {
                        app.route_native_press(
                            crate::dialog::KeyPress::code(code),
                            "automation-hold",
                            ctx,
                        );
                    }
                }
            }
            AutoStep::CalcFocus => {
                app.state.calc_input_focus = true;
                ctx.memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                });
            }
            AutoStep::FirmwareStart => app.handle_action(IdeAction::FirmwareStart, ctx),
            AutoStep::FirmwarePowerOff => app.handle_action(IdeAction::FirmwarePowerOff, ctx),
            AutoStep::FirmwareShutDown => app.handle_action(IdeAction::FirmwareShutDown, ctx),
            AutoStep::FirmwareReset => app.handle_action(IdeAction::FirmwareResetConfirmed, ctx),
            AutoStep::KillHelper => {
                if let Some(f) = &app.firmware {
                    f.kill_helper();
                }
            }
            AutoStep::FirmwareRestart => app.handle_action(IdeAction::FirmwareRestart, ctx),
            AutoStep::Import => app.handle_action(IdeAction::ImportToCalculator, ctx),
            AutoStep::DragLcd(x0, y0, x1, y1) => {
                let rect = app.display.last_display_rect;
                let scale = rect.width() / 320.;
                let start = rect.min + egui::vec2(f32::from(x0) + 0.5, f32::from(y0) + 0.5) * scale;
                let end = rect.min + egui::vec2(f32::from(x1) + 0.5, f32::from(y1) + 0.5) * scale;
                self.pending_drag.push_back(vec![
                    egui::Event::PointerMoved(start),
                    egui::Event::PointerButton {
                        pos: start,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
                for i in 1..=8 {
                    self.pending_drag.push_back(vec![egui::Event::PointerMoved(
                        start + (end - start) * (i as f32 / 8.),
                    )]);
                }
                self.pending_drag
                    .push_back(vec![egui::Event::PointerButton {
                        pos: end,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    }]);
            }
            AutoStep::ClickLcd(x, y) => {
                let rect = app.display.last_display_rect;
                let scale = rect.width() / 320.0;
                let pos = rect.min + egui::vec2(x as f32 + 0.5, y as f32 + 0.5) * scale;
                self.pending_events.extend([
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
            }
            AutoStep::Screenshot(path) if app.state.firmware_backend => {
                // The firmware LCD as last streamed by the live session.
                let frame = app
                    .firmware
                    .as_ref()
                    .and_then(|f| f.latest.lock().unwrap_or_else(|e| e.into_inner()).clone());
                let result = match frame {
                    Some(frame) => {
                        let rgba: Vec<u8> = frame
                            .pixels
                            .iter()
                            .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255])
                            .collect();
                        let image = egui::ColorImage::from_rgba_unmultiplied([320, 240], &rgba);
                        save_color_image(&image, &path)
                    }
                    None => Err("no firmware frame yet".into()),
                };
                self.record_lcd_screenshot(app, "firmware_lcd", path, result);
            }
            AutoStep::CalcKey(code) => {
                app.state.set_key_down(code, true);
                if app.state.firmware_backend {
                    app.send_calc_transition(code, true);
                    app.send_calc_transition(code, false);
                } else {
                    app.route_native_press(crate::dialog::KeyPress::code(code), "automation", ctx);
                }
                app.state.set_key_down(code, false);
                app.controller.shared.set_key_down(code, false);
            }
            AutoStep::CalcTouch { status, x, y } => {
                if let Some(f) = &app.firmware {
                    f.send(ppl_engine::session::Command::Touch { status, x, y });
                }
            }
            AutoStep::Screenshot(path) => {
                if app.native_tools.page.is_some() {
                    app.request_composed_lcd(
                        super::native_lcd_capture::CaptureAction::Save {
                            path,
                            automation_step: Some(self.next - 1),
                        },
                        ctx,
                    );
                    return;
                }
                let result = app
                    .capture_compare_frame()
                    .ok_or_else(|| "no current frame from the selected engine".to_owned())
                    .and_then(|(grob, _)| grob.save_png(&path).map_err(|error| error.to_string()));
                self.record_lcd_screenshot(app, "native_lcd", path, result);
            }
            AutoStep::FocusEditor => {
                if let Some(tab) = app.editor.active_tab() {
                    let id = crate::ide::editor::view::edit_id(tab.id);
                    ctx.memory_mut(|m| m.request_focus(id));
                }
            }
            AutoStep::ClickCalculator => {
                let pos = app.display.last_display_rect.center();
                self.pending_events.extend([
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
            }
            AutoStep::ClickCalculatorKey(code) => {
                if let Some(key) = crate::ide::keypad::KEYS.iter().find(|key| key.code == code) {
                    let lcd = app.display.last_display_rect;
                    let scale = lcd.width() / 320.0;
                    let origin = lcd.min - egui::vec2(28.0, 58.0) * scale;
                    let pos = key.rect(origin, scale).center();
                    self.pending_events.extend([
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ]);
                }
            }
            AutoStep::ClickUiControl(name) => {
                if let Some(rect) = app
                    .state
                    .automation_ui_controls
                    .get(&name)
                    .copied()
                    .filter(|_| app.state.firmware_backend)
                {
                    let pos = rect.center();
                    self.pending_events.extend([
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ]);
                } else {
                    self.timeouts.push(self.next);
                    self.timeout_details.push(serde_json::json!({
                        "step": self.next,
                        "kind": "ClickUiControl",
                        "reason": format!("no visible UI control {name}"),
                    }));
                    tracing::warn!("automation: no visible UI control {name}");
                    app.console
                        .print_error(format!("No visible UI control {name}"));
                }
            }
            AutoStep::Snapshot(path) => {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(path, self.dump_state(app, ctx));
            }
            AutoStep::Detach => {
                if let Some(parent) = self.dump_path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let snapshot = self.dump_state(app, ctx);
                let _ = std::fs::write(&self.dump_path, snapshot);
                self.dumped = true;
            }
            AutoStep::NativeApp(name) => {
                app.handle_native_tool_request(super::native_tools::Request::SelectApp(name), ctx);
                let page = super::native_tools::NativeTools::entry_page(
                    &app.native_tools.memory.selected_app,
                );
                app.native_tools.open(page);
                if page == super::native_tools::Page::Plot {
                    app.native_tools.plot(app.controller.session_snapshot());
                }
            }
            AutoStep::NativeTool(name) => {
                use super::native_tools::Page;
                let page = match name.as_str() {
                    "apps" => Page::Apps,
                    "symbolic" => Page::Symbolic,
                    "plot" => Page::Plot,
                    "numeric" => Page::Numeric,
                    "settings" => Page::Settings,
                    "programs" => Page::Programs,
                    "lists" => Page::Lists,
                    "matrices" => Page::Matrices,
                    "notes" => Page::Notes,
                    "variables" => Page::Variables,
                    "templates" => Page::Templates,
                    "help" => Page::Help,
                    "info" => Page::Info,
                    _ => Page::Toolbox,
                };
                app.native_tools.open(page);
            }
            AutoStep::NativeObject {
                kind,
                name,
                content,
            } => {
                use super::native_tools::Request;
                let request = match kind.as_str() {
                    "program" => Request::SaveProgram(name, content),
                    "note" => Request::SaveNote(name, content),
                    "delete_program" => Request::DeleteProgram(name),
                    "delete_note" => Request::DeleteNote(name),
                    "delete_variable" => Request::DeleteVariable(name),
                    _ => Request::StoreVariable(name, content),
                };
                app.handle_native_tool_request(request, ctx);
            }
            AutoStep::NativeCas(expression) => {
                app.switch_native_environment(true, ctx);
                app.state.native.edit(|e| e.set_text(&expression));
                app.submit_native_home(ctx);
            }
            AutoStep::NativeHome => app.handle_action(IdeAction::NativeHome, ctx),
            AutoStep::NativeCatalog => app.handle_action(IdeAction::NativeCatalog, ctx),
            AutoStep::IdeSettings => app.handle_action(IdeAction::ShowSettingsDialog, ctx),
            AutoStep::ResearchDiagnostics(path) => {
                app.state.full_system_build_root = path;
                app.handle_action(IdeAction::ShowResearchDiagnostics, ctx);
            }
            AutoStep::ResearchRun(case) => {
                app.dialogs
                    .research
                    .start_case(ctx, &app.state.full_system_build_root, &case);
            }
            AutoStep::Paste(text) => self.pending_events.push(egui::Event::Paste(text)),
            AutoStep::Type(text) => {
                for ch in text.chars() {
                    self.pending_events.push(match ch {
                        '\n' => key_event(egui::Key::Enter, egui::Modifiers::NONE),
                        '\t' => key_event(egui::Key::Tab, egui::Modifiers::NONE),
                        c => egui::Event::Text(c.to_string()),
                    });
                }
            }
            AutoStep::Key {
                key,
                shift,
                command,
            } => {
                let mut m = egui::Modifiers::NONE;
                m.shift = shift;
                if command {
                    m |= egui::Modifiers::COMMAND;
                }
                self.pending_events.push(key_event(key, m));
                self.pending_events.push(egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: m,
                });
            }
            AutoStep::Goto(line, col) => {
                app.handle_action(
                    IdeAction::NavigateToLocation {
                        tab: None,
                        line,
                        col,
                    },
                    ctx,
                );
            }
            AutoStep::Select(start, end) => {
                if let Some(tab) = app.editor.active_tab_mut() {
                    tab.select(start, end);
                }
            }
            AutoStep::FontSize(size) => app.state.editor_font_size = size,
            AutoStep::Resize(w, h) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
            }
            AutoStep::WaitMs(_) => unreachable!("handled in pump"),
            AutoStep::WindowScreenshot(path) => {
                self.screenshot_deadline =
                    Some(std::time::Instant::now() + std::time::Duration::from_secs(10));
                self.pending_screenshot = Some(path);
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            AutoStep::CalculatorWindowScreenshot(path) => {
                app.calc_window_screenshot = None;
                self.screenshot_deadline =
                    Some(std::time::Instant::now() + std::time::Duration::from_secs(3));
                self.pending_screenshot = Some(path);
                ctx.send_viewport_cmd_to(
                    crate::ide::calc_window::viewport_id(),
                    egui::ViewportCommand::Screenshot(Default::default()),
                );
            }
            AutoStep::Pointer { pos, button } => {
                self.pending_events.push(egui::Event::PointerMoved(pos));
                if let Some(button) = button {
                    for pressed in [true, false] {
                        self.pending_events.push(egui::Event::PointerButton {
                            pos,
                            button,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        });
                    }
                }
            }
            AutoStep::DetachCalculator(detach) => {
                app.handle_action(IdeAction::DetachCalculator(detach), ctx);
            }
            AutoStep::SelectTab(i) => {
                if i < app.editor.tabs.len() {
                    app.editor.active_tab_index = i;
                }
            }
            AutoStep::Dock(tab) => {
                use crate::ide::DockTab;
                app.state.show_bottom_dock = true;
                app.state.active_dock_tab = match tab.as_str() {
                    "problems" => DockTab::Problems,
                    "variables" => DockTab::Variables,
                    "callstack" => DockTab::CallStack,
                    _ => DockTab::Output,
                };
            }
            AutoStep::Layout(mode) => app.handle_action(
                IdeAction::SetLayout(match mode.as_str() {
                    "editor" => super::layout::WorkspaceLayout::Editor,
                    "calculator" => super::layout::WorkspaceLayout::Calculator,
                    _ => super::layout::WorkspaceLayout::Split,
                }),
                ctx,
            ),
            AutoStep::CalculatorMode(mode) => app.handle_action(
                IdeAction::SetCalculatorMode(if mode == "screen" {
                    super::layout::CalculatorMode::ScreenOnly
                } else {
                    super::layout::CalculatorMode::Full
                }),
                ctx,
            ),
            AutoStep::Backend(firmware) => {
                // Scripts select one engine for everything, as before the
                // run target was separate; nothing of it is saved.
                app.run_target_override = Some(firmware);
                app.handle_action(IdeAction::SelectBackend(firmware), ctx)
            }
            AutoStep::StateSnapshot(label) => {
                let mut state: serde_json::Value =
                    serde_json::from_str(&self.dump_state(app, ctx)).unwrap_or_default();
                if let Some(o) = state.as_object_mut() {
                    o.remove("snapshots");
                }
                self.snapshots.push(serde_json::json!({
                    "label": label,
                    "t_ms": self.started.elapsed().as_millis() as u64,
                    "ui_frame": ctx.cumulative_frame_nr(),
                    "state": state,
                }));
            }
            AutoStep::Exit => self.finish(app, ctx),
        }
    }

    /// Dumps the observable IDE state and closes the window.
    fn finish(&mut self, app: &mut IdeDesktopApp, ctx: &egui::Context) {
        if self.dumped {
            return;
        }
        self.dumped = true;
        // Automation is not an interactive user: allow closing even with
        // unsaved buffers (the dump preserves their content).
        app.close_confirmed = true;
        let dump = self.dump_state(app, ctx);
        if let Some(parent) = self.dump_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::write(&self.dump_path, dump) {
            tracing::error!(path = %self.dump_path.display(), "automation: failed to write dump: {e}");
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn dump_state(&mut self, app: &mut IdeDesktopApp, ctx: &egui::Context) -> String {
        use serde_json::json;

        let states: Vec<String> = (0..app.editor.tabs.len())
            .map(|i| format!("{:?}", app.analysis_state(i)))
            .collect();
        let tabs: Vec<_> = app
            .editor
            .tabs
            .iter_mut()
            .zip(states)
            .map(|(t, analysis_state)| {
                let diagnostics: Vec<_> = t
                    .current_diagnostics()
                    .iter()
                    .map(|d| {
                        json!({
                            "line": d.line, "col": d.col,
                            "message": d.message,
                            "code": d.code,
                            "class": d.class.label(),
                            "provenance": d.provenance,
                            "is_error": matches!(d.severity, ppl_syntax::diag::Severity::Error),
                        })
                    })
                    .collect();
                let revision = t.revision();
                let firmware = t.current_firmware().map(|f| {
                    json!({
                        "revision": f.revision,
                        "failure": f.failure,
                        "items": f.items.iter().map(|d| json!({
                            "line": d.line, "col": d.col, "message": d.message,
                            "provenance": d.provenance,
                            "span": [d.span.start, d.span.end],
                        })).collect::<Vec<_>>(),
                    })
                });
                json!({
                    "title": t.title,
                    "debug_snapshot": t.debug_source.is_some(),
                    "modified": t.modified,
                    "path": t.path.as_ref().map(|p| p.display().to_string()),
                    "content": t.content,
                    "breakpoints": t.breakpoints.iter().collect::<Vec<_>>(),
                    "analysis_state": analysis_state,
                    "revision": revision,
                    "diagnostics": diagnostics,
                    "firmware": firmware,
                    "cache": {
                        "analyses": t.doc.stats.analyses,
                        "layouts": t.doc.stats.layouts,
                    },
                })
            })
            .collect();

        let state = &app.state;
        let terminal = app
            .controller
            .shared
            .terminal_lines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let outcome = match app.controller.outcome() {
            Some(crate::ide::execution::WorkerOutcome::Success {
                value_str,
                steps,
                elapsed,
            }) => json!({
                "kind": "success", "value": value_str, "steps": steps,
                "elapsed_ms": elapsed.as_millis() as u64,
            }),
            Some(crate::ide::execution::WorkerOutcome::Error(e)) => json!({
                "kind": "error", "message": e.to_string(),
            }),
            None => json!({"kind": "none"}),
        };

        let mut dump = json!({
            "vm_state": state.vm_state.label(),
            "status_message": state.status_message,
            "show_compare": state.show_compare,
            "screen_comparison": app.compare.snapshot_summary(),
            "cursor_line": state.cursor_line,
            "cursor_col": state.cursor_col,
            "paused_line": state.paused_line,
            "debug_pause": app.debugger.snapshot.as_ref().map(|snapshot| json!({
                "source": snapshot.source.as_ref().map(|id| &id.name), "line": snapshot.line, "col": snapshot.col,
                "function": snapshot.function, "depth": snapshot.depth,
                "frames": snapshot.frames.iter().map(|frame|json!({
                    "source":frame.source.as_ref().map(|id|&id.name),"function":frame.function,"line":frame.line,"col":frame.col,
                    "locals":frame.locals.iter().map(|v|json!({"name":v.name,"value":v.preview})).collect::<Vec<_>>(),
                    "globals":frame.globals.iter().map(|v|json!({"name":v.name,"value":v.preview})).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            })),
            "worker_alive": app.controller.worker_alive(),
            "worker_outcome": outcome,
            "console": app.console.messages.iter().map(|m| json!({
                "text": m.text, "is_error": m.is_error, "is_diagnostic": m.is_diagnostic,
            })).collect::<Vec<_>>(),
            "terminal": terminal,
            "problems": app.problems.items.iter().map(|p| json!({
                "line": p.line, "col": p.col, "message": p.message,
                "code": p.code, "class": p.class.label(), "file": p.file,
                "provenance": p.provenance,
                "tab": p.tab.map(|t| format!("{t:?}")),
                "is_error": matches!(p.severity, ppl_syntax::diag::Severity::Error),
            })).collect::<Vec<_>>(),
            "problems_title": app.problems.title(),
            "problems_empty_message": app.problems.empty_message(),
            "status_analysis": state.analysis.label(),
            "status_firmware": state.firmware_verdict.as_ref().map(|v| v.0.clone()),
            "firmware_passed": app.problems.firmware_passed,
            "firmware_status": app.firmware_status,
            "check_pending": app.check_pending(),
            "analysis": format!("{:?}", state.analysis),
            "editor_font_size": state.editor_font_size,
            "panel_sizes": {
                "explorer": state.explorer_width,
                "calculator": state.calculator_width,
                "bottom": state.bottom_height,
            },
            "cursor_char": app.editor.active_tab().and_then(|t| {
                let st = egui::text_edit::TextEditState::load(
                    ctx,
                    crate::ide::editor::view::edit_id(t.id),
                )?;
                st.cursor.char_range().map(|r| r.primary.index)
            }),
            "window_captures": self.captures,
            "snapshots": self.snapshots,
            "window": {
                "focused": ctx.input(|i| i.focused),
                "screen_points": [ctx.screen_rect().width(), ctx.screen_rect().height()],
                "pixels_per_point": ctx.pixels_per_point(),
            },
            "tabs": tabs,
            "active_tab": app.editor.active_tab_index,
            "recent_files": state.recent_files.iter()
                .map(|p| p.display().to_string()).collect::<Vec<_>>(),
            "screen_generation": app.controller.shared.screen_generation
                .load(std::sync::atomic::Ordering::SeqCst),
            "display_generation": app.display.last_generation,
            "native_view_generation": app.native_display_generation(),
            "native_session":app.native_input_snapshot(),
            "calculator_mode": format!("{:?}", state.calculator_mode),
            "layout": format!("{:?}", state.layout),
            "lcd_rect": {
                "min": [app.display.last_display_rect.min.x, app.display.last_display_rect.min.y],
                "max": [app.display.last_display_rect.max.x, app.display.last_display_rect.max.y],
            },
        });
        dump["calc_window"] = json!({
            "prefs": state.calc_window,
            "windowed": app.calculator_windowed(),
            "presentation": format!("{:?}", app.presentation),
            "ide_window_open": app.ide_window_open,
        });
        dump["screenshot_results"] = json!(self.screenshots);
        dump["calculator_font"] = app.native_fonts.snapshot();
        dump["native_model_results"] = json!(app.native_tools.memory.models.results);
        dump["native_plot_trace"] = json!(app.native_tools.trace);
        dump["calculator_cas"] = json!(app.controller.session_snapshot().cas);
        dump["native_tools"] = json!({"page":app.native_tools.page,"memory":app.native_tools.memory,"error":app.native_tools.error,"plot_points":app.native_tools.plot_samples(),"detail_plot":app.native_tools.detail_plot(),"table":app.native_tools.numeric_table(),"integer_edit":app.native_tools.integer_edit,"calculating":app.native_tools.calculating()});
        dump["native_tools"]["help"] = app.native_tools.help_snapshot();
        let cell = app.native_tools.graph3d_numeric_cell();
        dump["native_tools"]["graph3d_numeric_row"] = json!(cell.map(|[row, _]| row));
        dump["native_tools"]["graph3d_numeric_cell"] = json!(cell);
        dump["native_tools"]["graph3d_trace_point"] = json!(app.native_tools.graph3d_trace_point());
        dump["native_tools"]["trace_points"] = json!(app.native_tools.trace_samples());
        let memory = app.controller.session_snapshot();
        dump["native_tools"]["statistics_trace"] =
            app.native_tools.statistics_trace_snapshot(&memory);
        dump["native_tools"]["statistics_plot_definition"] =
            serde_json::json!(app.native_tools.statistics_plot_definition());
        dump["calculator_app_settings"] = json!(
            memory
                .app_settings
                .iter()
                .map(|(name, s)| (
                    name.clone(),
                    json!({"angle":s.angle,"format":s.format,"digits":s.digits,"complex":s.complex})
                ))
                .collect::<serde_json::Map<String, serde_json::Value>>()
        );
        let mut numeric = memory.app_numeric_settings.clone();
        numeric
            .entry(memory.active_app.clone())
            .or_insert_with(|| memory.app_numeric_settings());
        dump["calculator_app_numeric_settings"]=json!(numeric.iter().map(|(name,s)|(name.clone(),json!({"start":s.start.to_string(),"step":s.step.to_string(),"zoom":s.zoom.to_string(),"kind":s.kind,"independent":s.independent.iter().map(ToString::to_string).collect::<Vec<_>>()}))).collect::<serde_json::Map<String,serde_json::Value>>());
        dump["native_numeric_values"] = json!(
            app.native_tools
                .numeric_typed_table()
                .iter()
                .map(|row| row
                    .iter()
                    .map(|v| v.as_ref().map(super::native::portable_json))
                    .collect::<Vec<_>>())
                .collect::<Vec<_>>()
        );
        dump["calculator_numeric_version"] = json!(memory.settings.numeric_version.code());
        dump["calculator_app_numeric_values"]=json!(numeric.iter().map(|(name,s)|(name.clone(),json!({"start":ppl_vm::session::encode_value(&ppl_vm::PortableValue::Real(s.start)),"step":ppl_vm::session::encode_value(&ppl_vm::PortableValue::Real(s.step)),"zoom":ppl_vm::session::encode_value(&ppl_vm::PortableValue::Real(s.zoom)),"independent":s.independent.iter().map(|v|ppl_vm::session::encode_value(&ppl_vm::PortableValue::Real(*v))).collect::<Vec<_>>()}))).collect::<serde_json::Map<String,serde_json::Value>>());
        dump["calculator_home_settings"] = json!({"angle":format!("{:?}",memory.settings.angle),"format":memory.settings.hformat,"digits":memory.settings.hdigits});
        dump["calculator_memory"] = json!(
            memory
                .globals
                .iter()
                .map(|(k, v)| (k.clone(), super::native::portable_json(v)))
                .collect::<serde_json::Map<String, serde_json::Value>>()
        );
        dump["calculator_programs"] = json!(memory.programs);
        dump["calculator_notes"] = json!(memory.notes);

        dump["research_diagnostics_open"] = json!(app.dialogs.research.open);
        dump["research_result"] = json!(app.dialogs.research.execution_result());
        dump["full_system_build_root"] = json!(state.full_system_build_root);
        // M12: the firmware session (added separately: json! recursion).
        let frame_generation = app.firmware.as_ref().and_then(|f| {
            f.latest
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .map(|fr| fr.generation)
        });
        let unsupported: Vec<_> = state
            .firmware_unsupported
            .iter()
            .map(|(id, name, pc)| json!({"id": id, "name": name, "caller_pc": pc}))
            .collect();
        for (key, value) in [
            ("firmware_session", json!(state.firmware_session.label())),
            (
                "firmware_session_id",
                json!(app.firmware.as_ref().map(|f| f.session_id)),
            ),
            ("firmware_alive", json!(app.firmware_alive())),
            ("firmware_live_save", json!(app.firmware_live_save)),
            (
                "firmware_live_save_result",
                json!(app.firmware_live_save_result),
            ),
            ("firmware_resumed", json!(app.firmware_resumed)),
            ("firmware_status", json!(app.firmware_status)),
            (
                "firmware_program_running",
                json!(app.firmware_program_running),
            ),
            ("firmware_environment", json!(state.firmware.environment)),
            ("firmware_peripherals", json!(state.firmware_peripherals)),
            (
                "firmware_clipboard_available",
                json!(state.firmware_clipboard_available),
            ),
            ("firmware_frame_generation", json!(frame_generation)),
            ("firmware_unsupported", json!(unsupported)),
            (
                "keys_down",
                json!(state.keys_down.iter().collect::<Vec<_>>()),
            ),
            ("calc_input_focus", json!(state.calc_input_focus)),
            ("wait_timeouts", json!(self.timeouts)),
            ("wait_timeout_details", json!(self.timeout_details)),
            ("strict", json!(self.strict)),
            (
                "build",
                ppl_diag::build::current()
                    .and_then(|b| serde_json::from_str(&b.to_json()).ok())
                    .unwrap_or(serde_json::Value::Null),
            ),
            ("log_tail", json!(ppl_diag::ring::recent(100))),
        ] {
            dump[key] = value;
        }
        dump.to_string()
    }
}

fn key_event(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

/// Writes an RGBA screenshot as PNG.
fn save_color_image(image: &egui::ColorImage, path: &std::path::Path) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(
        std::io::BufWriter::new(file),
        image.size[0] as u32,
        image.size[1] as u32,
    );
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(image.as_raw())
        .map_err(|e| e.to_string())
}

/// Injects scripted input at the start of a frame, before any widget reads
/// it (no-op when not configured).
pub fn inject_raw_input(app: &mut IdeDesktopApp, input: &mut egui::RawInput) {
    if !input.focused {
        return;
    }
    if let Some(auto) = app.automation.as_mut() {
        if let Some(events) = auto.pending_drag.pop_front() {
            input.events.extend(events);
        }

        if let Some(pos) = auto.pending_pointer_release.take() {
            input.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
        }
        if !auto.pending_events.is_empty() {
            let events = std::mem::take(&mut auto.pending_events);
            for event in &events {
                if let egui::Event::PointerButton {
                    pos, pressed: true, ..
                } = event
                {
                    auto.pending_pointer_release = Some(*pos);
                }
            }
            input.events.extend(events);
        }
    }
}

/// Runs the automation (no-op when not configured).
pub fn maybe_pump(app: &mut IdeDesktopApp, ctx: &egui::Context) {
    if let Some(mut auto) = app.automation.take() {
        auto.pump(app, ctx);
        if !auto.dumped {
            app.automation = Some(auto);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_screenshot_is_written_before_implicit_exit_even_after_focus_loss() {
        let root = std::env::temp_dir().join(format!(
            "ppl-terminal-screenshot-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("screen.png");
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();
        let mut automation = Automation::new(
            vec![AutoStep::WindowScreenshot(path.clone())],
            root.join("state.json"),
        );
        let _ = ctx.run(
            egui::RawInput {
                focused: true,
                ..Default::default()
            },
            |ctx| automation.pump(&mut app, ctx),
        );
        assert_eq!(automation.next, 1);
        assert!(!automation.dumped);
        assert!(automation.pending_screenshot.is_some());
        let _ = ctx.run(
            egui::RawInput {
                focused: false,
                ..Default::default()
            },
            |ctx| automation.pump(&mut app, ctx),
        );
        assert!(
            !automation.dumped,
            "must wait for the asynchronous screenshot"
        );
        let _ = ctx.run(
            egui::RawInput {
                focused: false,
                events: vec![egui::Event::Screenshot {
                    viewport_id: egui::ViewportId::ROOT,
                    user_data: Default::default(),
                    image: std::sync::Arc::new(egui::ColorImage::new(
                        [2, 2],
                        vec![egui::Color32::GREEN; 4],
                    )),
                }],
                ..Default::default()
            },
            |ctx| automation.pump(&mut app, ctx),
        );
        assert!(automation.dumped);
        assert!(automation.pending_screenshot.is_none());
        assert_eq!(automation.captures.len(), 1);
        let decoder =
            png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
        let mut reader = decoder.read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let frame = reader.next_frame(&mut pixels).unwrap();
        assert_eq!((frame.width, frame.height), (2, 2));
        assert_eq!(&pixels[..frame.buffer_size()], &[0, 255, 0, 255].repeat(4));
        let dump: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("state.json")).unwrap()).unwrap();
        assert_eq!(
            dump["window_captures"][0]["pixels"],
            serde_json::json!([2, 2])
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Every checked-in script parses: a renamed step or key fails here,
    /// not as a silently shorter run under Xvfb.
    #[test]
    fn every_checked_in_script_parses() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/ide_xvfb_smoke/scripts");
        let mut parsed = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let json: serde_json::Value = serde_json::from_str(&text)
                .unwrap_or_else(|e| panic!("{}: not JSON: {e}", path.display()));
            // Case lists that the Python asserts read, not scripts.
            if json.is_array() {
                continue;
            }
            if let Err(error) = Automation::parse(&json) {
                panic!("{}: {error}", path.display());
            }
            parsed += 1;
        }
        assert!(
            parsed > 100,
            "only {parsed} scripts under {}",
            dir.display()
        );
    }

    #[test]
    fn a_strict_timeout_ends_the_script_with_exit_code_one_and_details() {
        let root = std::env::temp_dir().join(format!(
            "ppl-strict-timeout-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let dump = root.join("dump.json");
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();
        let mut automation = Automation::new(
            vec![
                AutoStep::WaitDialog("never".into(), 0),
                AutoStep::FontSize(17.0),
            ],
            dump.clone(),
        );
        automation.strict = true;
        let focused = || egui::RawInput {
            focused: true,
            ..Default::default()
        };
        let _ = ctx.run(focused(), |ctx| automation.pump(&mut app, ctx));
        assert_eq!(automation.timeouts, vec![0]);
        assert!(automation.pending_best_effort);
        // No renderer delivers the capture here: let it expire.
        automation.screenshot_deadline = Some(Instant::now());
        let _ = ctx.run(focused(), |ctx| automation.pump(&mut app, ctx));
        assert!(automation.dumped, "strict mode stops at the timeout");
        assert_eq!(automation.next, 1, "the step after the wait never ran");
        let failure = automation.failure.lock().unwrap().clone().unwrap();
        assert_eq!(failure.exit_code, 1);
        assert!(
            failure.message.contains("WaitDialog"),
            "{}",
            failure.message
        );
        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&dump).unwrap()).unwrap();
        assert_eq!(written["wait_timeouts"], serde_json::json!([0]));
        let detail = &written["wait_timeout_details"][0];
        assert_eq!(detail["kind"], "WaitDialog");
        assert_eq!(detail["unfocused_ms"], 0);
        assert!(detail["screenshot_error"].is_string(), "{detail}");
        assert_eq!(written["strict"], true);
        assert!(written["log_tail"].is_array());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn unknown_steps_and_keys_are_errors_not_skips() {
        let parse =
            |steps: serde_json::Value| Automation::parse(&serde_json::json!({ "steps": steps }));
        let error = parse(serde_json::json!([{"step": "run"}, {"step": "launch_rockets"}]))
            .err()
            .unwrap();
        assert_eq!(error, "step 1: unknown step `launch_rockets`");
        let error = parse(serde_json::json!([{"step": "key", "key": "NoSuchKey"}]))
            .err()
            .unwrap();
        assert!(error.contains("unknown key `NoSuchKey`"), "{error}");
        assert!(Automation::parse(&serde_json::json!({})).is_err());
        let strict = Automation::parse(
            &serde_json::json!({"strict": true, "steps": [{"step": "open_diagnostics"}]}),
        )
        .unwrap();
        assert!(strict.strict);
        assert!(matches!(strict.steps[0], AutoStep::OpenDiagnostics));
    }

    #[test]
    fn a_focused_detached_calculator_window_keeps_the_script_running() {
        let ctx = egui::Context::default();
        let mut app = IdeDesktopApp::default();
        let mut automation = Automation::new(
            vec![AutoStep::FontSize(17.0), AutoStep::FontSize(19.0)],
            std::env::temp_dir().join("ppl-detached-focus-unused.json"),
        );
        let unfocused = || egui::RawInput {
            focused: false,
            ..Default::default()
        };
        // The IDE window is in the background and no calculator window has
        // the keyboard: the script waits.
        let _ = ctx.run(unfocused(), |ctx| automation.pump(&mut app, ctx));
        assert_eq!(automation.next, 0);
        // The detached calculator window has the keyboard: the script goes on.
        app.state.calc_window.detached = true;
        app.state.calc_input_focus = true;
        let _ = ctx.run(unfocused(), |ctx| automation.pump(&mut app, ctx));
        assert_eq!(automation.next, 1);
        assert_eq!(app.state.editor_font_size, 17.0);
        // Calculator focus only counts while the calculator has its own window.
        app.state.calc_window.detached = false;
        let _ = ctx.run(unfocused(), |ctx| automation.pump(&mut app, ctx));
        assert_eq!(automation.next, 1);
    }

    #[test]
    fn repeated_layout_passes_do_not_merge_independent_input_steps() {
        let ctx = egui::Context::default();
        let mut app = IdeDesktopApp::default();
        let mut automation = Automation::new(
            vec![
                AutoStep::Key {
                    key: egui::Key::Escape,
                    shift: false,
                    command: false,
                },
                AutoStep::Key {
                    key: egui::Key::Enter,
                    shift: false,
                    command: false,
                },
            ],
            PathBuf::new(),
        );
        let output = ctx.run(Default::default(), |ctx| {
            automation.pump(&mut app, ctx);
            ctx.request_discard("exercise a repeated layout pass");
        });
        assert!(output.platform_output.num_completed_passes > 1);
        assert_eq!(automation.next, 1);
        assert_eq!(automation.pending_events.len(), 2);
        assert!(automation.pending_events.iter().all(|e| matches!(
            e,
            egui::Event::Key {
                key: egui::Key::Escape,
                ..
            }
        )));
        automation.pending_events.clear();
        let _ = ctx.run(Default::default(), |ctx| automation.pump(&mut app, ctx));
        assert_eq!(automation.next, 2);
        assert!(automation.pending_events.iter().all(|e| matches!(
            e,
            egui::Event::Key {
                key: egui::Key::Enter,
                ..
            }
        )));

        app.automation = Some(automation);
        let mut input = egui::RawInput {
            focused: false,
            ..Default::default()
        };
        inject_raw_input(&mut app, &mut input);
        assert!(input.events.is_empty());
        assert_eq!(app.automation.as_ref().unwrap().pending_events.len(), 2);
        input.focused = true;
        inject_raw_input(&mut app, &mut input);
        assert_eq!(input.events.len(), 2);
        assert!(app.automation.as_ref().unwrap().pending_events.is_empty());
    }
}
