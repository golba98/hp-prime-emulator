//! Native desktop IDE built on `eframe`/`egui`.
//!
//! `IdeDesktopApp` wires the editor, diagnostics, virtual calculator,
//! execution controller, and debugger panels into one eframe application.
//! The plain winit calculator window lives in [`crate::window`].

#[path = "app_variables.rs"]
mod app_variable_integration;
#[path = "app_calc_window.rs"]
mod calc_window_integration;
#[path = "app_catalog.rs"]
mod catalog_integration;
#[path = "app_check.rs"]
mod checking_integration;
#[path = "app_device.rs"]
mod device_integration;
#[path = "app_engine.rs"]
mod engine_integration;
#[path = "app_firmware.rs"]
mod firmware_integration;
#[path = "app_lcd_capture.rs"]
mod lcd_capture_integration;
#[path = "app_math_entry.rs"]
mod math_entry_integration;
#[path = "app_native_fonts.rs"]
mod native_font_integration;
#[path = "app_native.rs"]
mod native_integration;
#[path = "app_tools.rs"]
mod native_tools_integration;
#[path = "app_parity.rs"]
pub mod parity;
#[path = "app_statistics.rs"]
mod statistics_integration;
#[path = "app_user_keys.rs"]
mod user_keys_integration;
#[path = "app_workspace.rs"]
mod workspace;

/// Which window is the main one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Presentation {
    /// `ppl gui`: the IDE, with the calculator docked or detached.
    #[default]
    Ide,
    /// `ppl calc`: the calculator alone; the IDE opens as a second window.
    Calculator,
}

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::dialog::KeyPress;
use crate::ide::console::ConsolePanel;
use crate::ide::debugger::DebuggerPanel;
use crate::ide::diagnostics::{self, DiagnosticItem, DiagnosticsWorker};
use crate::ide::dialogs::DialogHost;
use crate::ide::display::CalculatorDisplay;
use crate::ide::editor::{EditorArea, EditorTab, SaveError, TabId};
use crate::ide::execution::ExecutionController;
use crate::ide::execution::WorkerOutcome;
use crate::ide::explorer::ProgramExplorer;
use crate::ide::keypad::VirtualKeypad;
use crate::ide::menu::MenuBar;
use crate::ide::native::{NativeOperation, NativeView};
use crate::ide::problems::ProblemsPanel;
use crate::ide::status::StatusBar;
use crate::ide::toolbar::ToolBar;
use crate::ide::{AnalysisState, DockTab, IdeAction, IdeAppState, IdePanel};
use crate::theme;

/// Native Desktop IDE Application implementing `eframe::App`.
pub struct IdeDesktopApp {
    catalog_task: Option<catalog_integration::CatalogTask>,
    catalog_program_return: Option<catalog_integration::CatalogProgramReturn>,
    native_lcd_capture: crate::ide::native_lcd_capture::NativeLcdCapture,
    tool_capture_stamp: Option<crate::ide::native_lcd_capture::CaptureStamp>,
    lcd_capture_actions: Vec<crate::ide::native_lcd_capture::CaptureAction>,
    pub native_tools: crate::ide::native_tools::NativeTools,
    pub(crate) native_fonts: crate::ide::native_fonts::NativeFonts,
    cas_task: Option<native_tools_integration::CasTask>,
    math_entry: Option<math_entry_integration::MathEntry>,
    model_task: Option<native_tools_integration::ModelTask>,
    app_variable_task: Option<app_variable_integration::AppVariableTask>,
    user_key_task: Option<user_keys_integration::UserKeyTask>,
    profile_ui_last: serde_json::Value,
    pub profile_problem: Option<String>,
    installed_catalog_sources: std::collections::BTreeMap<String, String>,
    installed_catalog_entries: Vec<crate::ide::native::CatalogEntry>,
    pub state: IdeAppState,
    /// Main window: the IDE or the calculator.
    pub presentation: Presentation,
    /// The IDE's own window has been made opaque (macOS).
    ide_window_opaque: bool,
    /// `ppl calc`: the IDE window is open.
    pub ide_window_open: bool,
    /// The calculator window's position when it (re)opened, applied once.
    calc_window_open_at: Option<egui::Pos2>,
    /// A root calculator window's restored position has been checked against
    /// the monitor (or was given explicitly and is left alone).
    calc_window_position_checked: bool,
    /// Inner size and level last requested for a root calculator window.
    calc_window_size_sent: Option<egui::Vec2>,
    calc_window_on_top_sent: Option<bool>,
    /// Automation: a capture of the detached calculator window.
    pub(crate) calc_window_screenshot: Option<std::sync::Arc<egui::ColorImage>>,
    pub firmware: Option<crate::ide::firmware::FirmwareClient>,
    /// A switched-off session whose helper may still be exiting; the next
    /// Start waits for it, since it holds the calculator profile.
    firmware_retired: Option<crate::ide::firmware::FirmwareClient>,
    /// The session whose frames the LCD texture shows.
    display_session: u64,
    /// The current session's last error, reported if it then closes.
    firmware_error: Option<String>,
    /// When an automatically started firmware began booting; cleared once it
    /// is ready or Native has taken over (see `app_engine.rs`).
    engine_boot_started: Option<std::time::Instant>,
    /// Where Run, Check and Debug go for this launch only, when the command
    /// line or an automation script says so; otherwise the saved preference.
    pub(crate) run_target_override: Option<bool>,
    /// Import requests awaiting their result.
    firmware_imports: std::collections::BTreeSet<u64>,
    /// A memory reset in progress (it waits for the helper to save and exit).
    firmware_reset: Option<std::sync::mpsc::Receiver<Result<std::path::PathBuf, String>>>,
    /// The user stopped the running firmware program; its cancelled
    /// result ends the run, it is not an error.
    firmware_stop_requested: bool,
    pub firmware_status: String,
    /// A live-session program is between body entry and return.
    pub firmware_program_running: bool,
    pub program_manager: crate::ide::programs::ProgramManager,
    /// USB presence light and the single device job slot.
    pub device: crate::ide::device::DeviceLink,
    /// The Send to calculator dialogs.
    pub send: crate::ide::send::SendFlow,
    /// Shared journal; tests can provide an isolated temporary store.
    program_store: ppl_programs::delete_store::Store,
    pub compare: crate::ide::compare::ScreenCompare,
    calc_status: Option<Result<ppl_programs::DeviceIdentity, crate::ide::device::JobError>>,
    calc_status_open: bool,
    explicit_check: Option<checking_integration::CheckJob>,
    /// The warm direct firmware checker (started on first Check).
    #[cfg(unix)]
    direct: checking_integration::DirectSlot,
    native_compile: Option<NativeCompileJob>,
    native_stopping: bool,
    native_restart: Option<egui::Context>,
    native_home_expression: Option<String>,
    firmware_state: crate::ide::VmExecutionState,
    native_vm_state: crate::ide::VmExecutionState,
    firmware_request: u64,
    pub(crate) firmware_live_save: Option<u64>,
    pub(crate) firmware_live_save_result: Option<Result<(), String>>,
    pub(crate) firmware_resumed: bool,
    pub(crate) firmware_environment: crate::ide::firmware::EnvironmentRequests,
    /// Session requests awaiting a result: request → (tab, revision, title)
    /// of the exact source sent, so a verdict lands only on that revision.
    firmware_pending: std::collections::BTreeMap<u64, (TabId, u64, String)>,
    /// Session requests that run the program (the rest are Checks).
    firmware_runs: std::collections::BTreeSet<u64>,
    last_touch: Option<ppl_vm::host::Touch>,
    touch_start_time: Option<std::time::Instant>,
    touch_sample_time: Option<std::time::Instant>,
    deferred_touch_end: Option<(ppl_vm::host::Touch, std::time::Instant)>,
    /// Calculator key each held PC key pressed, so releases match presses.
    pub(crate) pc_keys: crate::keymap::PcKeyTracker,
    pub menu_bar: MenuBar,
    pub toolbar: ToolBar,
    pub explorer: ProgramExplorer,
    pub editor: EditorArea,
    pub display: CalculatorDisplay,
    pub keypad: VirtualKeypad,
    pub console: ConsolePanel,
    pub problems: ProblemsPanel,
    pub debugger: DebuggerPanel,
    pub status_bar: StatusBar,
    pub dialogs: DialogHost,
    pub controller: ExecutionController,
    /// Optional scripted automation (see `ide::automation`).
    pub automation: Option<crate::ide::automation::Automation>,
    /// Background compiler for live diagnostics.
    diagnostics: DiagnosticsWorker,
    /// Live-diagnostic bookkeeping per tab.
    diag_requests: HashMap<TabId, DiagRequest>,
    native_catalog: std::sync::Arc<diagnostics::CatalogSnapshot>,
    native_catalog_key: Vec<(TabId, u64, String, String)>,
    /// Runtime problems from the last run, with the source revision that
    /// ran; shown only while the tab still has that revision.
    runtime_problems: Vec<(DiagnosticItem, u64)>,
    /// The program currently (or last) running.
    running: Option<RunningProgram>,
    /// Tabs and revisions the Problems panel was last built from.
    problems_key: Vec<(TabId, u64)>,
    /// (tab, revision) the outline was last built from.
    outline_key: Option<(TabId, u64)>,
    /// Last debugger pause generation seen by the UI.
    last_pause_gen: u64,
    /// Set once the user confirmed quitting with unsaved programs.
    pub(crate) close_confirmed: bool,
    /// Last calculator input focus state, for focus transition detection.
    pub(crate) last_calc_input_focus: bool,
}

struct NativeCompileJob {
    namespace: String,
    catalog: std::sync::Arc<diagnostics::CatalogSnapshot>,
    tab: TabId,
    revision: u64,
    file: ppl_syntax::SourceFile,
    run_entry: Option<String>,
    run_args: Option<String>,
    max_steps: Option<u64>,
    debug: bool,
    stop_at_entry: bool,
    run: bool,
    result: std::sync::mpsc::Receiver<diagnostics::Analysis>,
}

/// Quiet period after an edit before live diagnostics recompile.
const DIAGNOSTICS_DEBOUNCE: Duration = Duration::from_millis(250);

/// The exact source a run was compiled from.
#[derive(Debug, Clone)]
struct RunningProgram {
    namespace: String,
    catalog: std::sync::Arc<diagnostics::CatalogSnapshot>,
    tab: TabId,
    revision: u64,
    file: ppl_syntax::SourceFile,
}

#[derive(Debug, Clone, Copy)]
struct DiagRequest {
    /// Revision last sent to the worker (0: never).
    requested: u64,
    /// Revision last observed, and when it was first seen.
    seen: u64,
    seen_at: Instant,
}

impl Default for IdeDesktopApp {
    fn default() -> Self {
        Self {
            catalog_task: None,
            catalog_program_return: None,
            native_lcd_capture: Default::default(),
            tool_capture_stamp: None,
            lcd_capture_actions: Vec::new(),
            native_tools: Default::default(),
            native_fonts: Default::default(),
            cas_task: None,
            math_entry: None,
            model_task: None,
            app_variable_task: None,
            user_key_task: None,
            profile_ui_last: serde_json::Value::Null,
            profile_problem: None,
            installed_catalog_sources: Default::default(),
            installed_catalog_entries: Vec::new(),
            state: IdeAppState::default(),
            presentation: Presentation::Ide,
            ide_window_opaque: false,
            ide_window_open: false,
            calc_window_open_at: None,
            calc_window_position_checked: false,
            calc_window_size_sent: None,
            calc_window_on_top_sent: None,
            calc_window_screenshot: None,
            firmware: None,
            firmware_retired: None,
            display_session: 0,
            firmware_error: None,
            engine_boot_started: None,
            run_target_override: None,
            firmware_imports: Default::default(),
            firmware_reset: None,
            firmware_stop_requested: false,
            firmware_status: "Firmware not started".into(),
            firmware_program_running: false,
            program_manager: Default::default(),
            device: Default::default(),
            send: Default::default(),
            program_store: ppl_programs::delete_store::Store::new(std::path::Path::new(
                ppl_programs::DEFAULT_STORE_DIR,
            )),
            compare: Default::default(),
            calc_status: None,
            calc_status_open: false,
            explicit_check: None,
            #[cfg(unix)]
            direct: Default::default(),
            native_compile: None,
            native_stopping: false,
            native_restart: None,
            native_home_expression: None,
            firmware_state: crate::ide::VmExecutionState::Idle,
            native_vm_state: crate::ide::VmExecutionState::Idle,
            firmware_request: 0,
            firmware_live_save: None,
            firmware_live_save_result: None,
            firmware_resumed: false,
            firmware_environment: Default::default(),
            firmware_pending: Default::default(),
            firmware_runs: Default::default(),
            last_touch: None,
            touch_start_time: None,
            touch_sample_time: None,
            deferred_touch_end: None,
            pc_keys: crate::keymap::PcKeyTracker::default(),
            menu_bar: MenuBar::new(),
            toolbar: ToolBar::new(),
            explorer: ProgramExplorer::new(),
            editor: EditorArea::new(),
            display: CalculatorDisplay::new(),
            keypad: VirtualKeypad::new(),
            console: ConsolePanel::new(),
            problems: ProblemsPanel::new(),
            debugger: DebuggerPanel::new(),
            status_bar: StatusBar::new(),
            dialogs: DialogHost::new(),
            controller: {
                let controller = ExecutionController::new();
                controller
                    .shared
                    .app_variable_service
                    .store(true, std::sync::atomic::Ordering::Release);
                controller
            },
            automation: None,
            diagnostics: DiagnosticsWorker::new(None),
            diag_requests: HashMap::new(),
            native_catalog: Default::default(),
            native_catalog_key: Vec::new(),
            runtime_problems: Vec::new(),
            running: None,
            problems_key: Vec::new(),
            outline_key: None,
            last_pause_gen: 0,
            close_confirmed: false,
            last_calc_input_focus: false,
        }
    }
}

pub fn default_layout_config_path() -> Option<PathBuf> {
    if let Ok(config_home) = std::env::var("XDG_CONFIG_HOME") {
        Some(
            PathBuf::from(config_home)
                .join("hp-prime-emulator")
                .join("layout-v2.json"),
        )
    } else if let Ok(home) = std::env::var("HOME") {
        Some(
            PathBuf::from(home)
                .join(".config")
                .join("hp-prime-emulator")
                .join("layout-v2.json"),
        )
    } else {
        None
    }
}

// Older IDE instances write the legacy key/file on every autosave. Keep this
// schema separate so they cannot erase calculator names or new panel settings.
const PANEL_STATE_KEY: &str = "ide_panel_state_v2";

fn load_panel_preferences(
    storage: Option<&dyn eframe::Storage>,
    versioned_path: Option<&std::path::Path>,
) -> Option<crate::ide::PersistentPanelState> {
    let read_file = |path: &std::path::Path| {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
    };
    let read_key = |key: &str| {
        storage
            .and_then(|s| s.get_string(key))
            .and_then(|s| serde_json::from_str(&s).ok())
    };
    // The versioned file survives an older application's replacement of the
    // entire eframe store. Import legacy preferences only on first use.
    versioned_path
        .and_then(read_file)
        .or_else(|| read_key(PANEL_STATE_KEY))
        .or_else(|| read_key("ide_panel_state"))
        .or_else(|| versioned_path.and_then(|p| read_file(&p.with_file_name("layout.json"))))
}

impl IdeDesktopApp {
    /// The IDE as the window opens it: no program is open until the user
    /// creates or opens one (or one is given on the command line).
    pub(crate) fn for_window() -> Self {
        let app = Self {
            editor: EditorArea::empty(),
            ..Self::default()
        };
        // A fresh desktop uses the installed current reference model. Loading
        // a saved profile below restores its explicit model, including legacy.
        app.controller
            .mutate_memory(|memory| {
                memory.settings.numeric_version = ppl_math::NumericVersion::Current15751;
                Ok(())
            })
            .expect("fresh idle calculator session");
        app
    }

    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply_theme(&cc.egui_ctx);
        let mut app = Self::for_window();
        let path = default_layout_config_path();
        if let Some(p) = load_panel_preferences(cc.storage, path.as_deref()) {
            app.state.apply_persistent(&p);
        }
        app.initialize_native_memory();
        let root = app.state.workspace_root.clone();
        app.explorer.refresh_workspace(root.as_deref());
        app.device.start_polling(&cc.egui_ctx);
        // VM screen updates must repaint the window.
        let ctx = cc.egui_ctx.clone();
        app.controller
            .shared
            .set_redraw_callback(move || ctx.request_repaint());
        let ctx = cc.egui_ctx.clone();
        app.controller
            .bridge
            .set_wake_ui(move || ctx.request_repaint());
        // Diagnostics results arrive from a worker thread; repaint to show them.
        let ctx = cc.egui_ctx.clone();
        app.diagnostics = DiagnosticsWorker::new(Some(Box::new(move || ctx.request_repaint())));
        app.refresh_native_fonts(&cc.egui_ctx);
        app
    }

    pub fn execution_busy(&self) -> bool {
        if self.cas_task.is_some() || self.model_task.is_some() {
            return true;
        }
        if self.state.firmware_backend {
            matches!(self.firmware_state, crate::ide::VmExecutionState::Running)
        } else {
            // The operation owns its result until the UI applies the worker outcome.
            self.controller.worker_alive()
                || self.state.native.operation.is_some()
                || self.native_compile.is_some()
                || self.native_stopping
        }
    }

    pub fn open_file(&mut self, path: PathBuf) {
        // Decodes UTF-8 / UTF-16 / containers and remembers the format, so
        // saving writes the file back the way it was.
        if let Ok(tab) = EditorTab::open(path.clone()) {
            self.editor.open_tab(tab);
            self.state.recent_files.retain(|p| p != &path);
            self.state.recent_files.insert(0, path.clone());
            if self.state.recent_files.len() > 10 {
                self.state.recent_files.truncate(10);
            }
            self.state.status_message = format!(
                "Opened {}",
                path.file_name().and_then(|n| n.to_str()).unwrap_or("file")
            );
        } else {
            self.state.status_message = format!("Could not open {}", path.display());
        }
    }

    /// Saves the active tab (optionally to `path`), without dialogs. The
    /// file keeps its original encoding and line endings.
    pub(crate) fn save_active_tab(&mut self, path: Option<PathBuf>) -> Result<(), SaveError> {
        let Some(tab) = self.editor.active_tab_mut() else {
            return Err(SaveError::NoPath);
        };
        let result = tab.save(path);
        self.state.status_message = match &result {
            Ok(()) => format!("Saved {}", tab.title),
            Err(e) => format!("Not saved: {e}"),
        };
        result
    }

    /// Asks for a file name and saves the active tab there.
    fn save_active_tab_as(&mut self) {
        let suggested = self
            .editor
            .active_tab()
            .map(|t| t.title.clone())
            .unwrap_or_else(|| "Untitled.ppl".into());
        if let Some(file) = rfd::FileDialog::new()
            .add_filter("PPL Program", &["hpprgm", "ppl", "txt"])
            .set_file_name(suggested)
            .save_file()
        {
            let _ = self.save_active_tab(Some(file));
        }
    }

    /// Populates the run configuration dialog from the active buffer's
    /// exported functions and opens it.
    fn open_run_config(&mut self) {
        let Some(tab) = self.editor.active_tab_mut() else {
            self.state.status_message = "No program open to configure".to_string();
            return;
        };
        tab.sync();
        let entries = tab
            .doc
            .analysis()
            .symbols
            .functions
            .iter()
            .filter(|f| f.exported)
            .map(|f| (f.name.clone(), f.params.len()))
            .collect::<Vec<_>>();
        self.dialogs.run_config_selected = entries
            .iter()
            .position(|(name, _)| Some(name) == tab.run_entry.as_ref())
            .unwrap_or(0);
        self.dialogs.run_config_args = tab.run_args.clone();
        self.dialogs.run_config_entries = entries;
        self.dialogs.show_run_config = true;
    }

    /// Compiles the active buffer's current text and, only if it compiles,
    /// runs exactly that program on the background worker. The compile
    /// result also becomes the tab's diagnostics for that revision, so the
    /// Problems panel and the executed bytecode always match.
    fn run_source(&mut self, debug: bool, stop_at_entry: bool, ctx: &egui::Context) {
        self.begin_native_compile(true, debug, stop_at_entry, ctx);
    }

    fn refresh_native_sources(&mut self) {
        let key: Vec<_> = self
            .editor
            .tabs
            .iter_mut()
            .filter(|tab| tab.debug_source.is_none())
            .map(|tab| {
                (
                    tab.id,
                    tab.revision(),
                    tab.path
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default(),
                    tab.title.clone(),
                )
            })
            .collect();
        if self.native_catalog_key == key {
            return;
        }
        let mut catalog = diagnostics::CatalogSnapshot {
            generation: self.native_catalog.generation + 1,
            ..Default::default()
        };
        for tab in self
            .editor
            .tabs
            .iter()
            .filter(|tab| tab.debug_source.is_none())
        {
            let name = Self::native_namespace(tab);
            let revision = key.iter().find(|(id, _, _, _)| *id == tab.id).unwrap().1;
            catalog.sources.insert(
                name.clone(),
                ppl_vm::ModuleSource {
                    identity: ppl_vm::SourceIdentity::new(&name, tab.content.clone()),
                    source: tab.content.clone(),
                },
            );
            catalog
                .tabs
                .insert(name, (tab.id, revision, tab.title.clone()));
        }
        for (name, (tab, revision, _)) in &catalog.tabs {
            if self
                .native_catalog
                .tabs
                .get(name)
                .is_some_and(|(_, old, _)| old == revision)
                && let Some(request) = self.diag_requests.get_mut(tab)
            {
                request.requested = 0;
            }
        }
        self.native_catalog = std::sync::Arc::new(catalog);
        self.native_catalog_key = key;
        // A dependency edit invalidates callers too. Coalesced background
        // checks are rebuilt from the new immutable snapshot.
        for tab in &mut self.editor.tabs {
            tab.analysis = None;
        }
    }
    fn native_namespace(tab: &EditorTab) -> String {
        tab.path
            .as_ref()
            .map(|path| {
                path.canonicalize()
                    .unwrap_or_else(|_| path.clone())
                    .display()
                    .to_string()
            })
            .unwrap_or_else(|| format!("<untitled:{:?}>/{}", tab.id, tab.title))
    }

    fn begin_native_compile(
        &mut self,
        run: bool,
        debug: bool,
        stop_at_entry: bool,
        ctx: &egui::Context,
    ) {
        if self.native_compile.is_some() || (run && self.controller.running()) {
            self.state.status_message = "A program is already running (use Stop first)".into();
            return;
        }
        self.refresh_native_sources();
        let catalog = self.native_catalog.clone();
        let caller = self.state.native.idle_caller();
        let home_expression = if run {
            self.native_home_expression.take()
        } else {
            None
        };
        let Some(tab) = self.editor.active_tab_mut() else {
            return;
        };
        let revision = tab.revision();
        let tab_id = tab.id;
        let source_identity = Self::native_namespace(tab);
        let file = ppl_syntax::SourceFile::new(&tab.title, &tab.content);
        let run_entry = tab.run_entry.clone();
        let run_args = Some(tab.run_args.trim().to_owned()).filter(|a| !a.is_empty());
        if tab.debug_source.is_some() {
            self.state.status_message =
                "Debug source snapshots cannot be executed; select the original source tab".into();
            return;
        }
        self.controller.bridge.set_breakpoints(&tab.breakpoints);
        self.controller.bridge.set_source_breakpoints(
            self.editor
                .tabs
                .iter()
                .filter(|tab| tab.debug_source.is_none())
                .map(|tab| {
                    (
                        ppl_vm::SourceIdentity::new(
                            Self::native_namespace(tab),
                            tab.content.clone(),
                        ),
                        tab.breakpoints.clone(),
                    )
                })
                .collect(),
        );
        let (tx, result) = std::sync::mpsc::channel();
        let compile_catalog = catalog.clone();
        let compile_root = source_identity.clone();
        let wake = ctx.clone();
        std::thread::spawn(move || {
            let analysis = diagnostics::analyze_catalog(&compile_root, &compile_catalog, revision);
            let _ = tx.send(analysis);
            wake.request_repaint();
        });
        self.native_compile = Some(NativeCompileJob {
            namespace: source_identity,
            catalog,
            tab: tab_id,
            revision,
            file,
            run_entry,
            run_args,
            max_steps: self
                .dialogs
                .max_steps_input
                .trim()
                .parse::<u64>()
                .ok()
                .filter(|n| *n > 0),
            debug,
            stop_at_entry,
            run,
            result,
        });
        self.mark_requested(tab_id, revision);
        if run {
            self.release_native_input();
            self.state.native.begin(
                NativeOperation::Program {
                    label: self
                        .editor
                        .active_tab()
                        .map(|t| t.title.clone())
                        .unwrap_or_default(),
                    home_expression,
                },
                caller,
            );
            self.focus_native_calculator(ctx);
            self.state.vm_state = crate::ide::VmExecutionState::Running;
        }
        self.state.status_message = "Compiling current source…".into();
    }

    fn poll_native_compile(&mut self) {
        let Some(analysis) = self
            .native_compile
            .as_ref()
            .and_then(|j| j.result.try_recv().ok())
        else {
            return;
        };
        self.refresh_native_sources();
        let job = self.native_compile.take().unwrap();
        let NativeCompileJob {
            namespace,
            catalog,
            tab: tab_id,
            revision,
            file,
            run_entry,
            run_args,
            max_steps,
            debug,
            stop_at_entry,
            run,
            ..
        } = job;
        if catalog.generation != self.native_catalog.generation {
            if run {
                self.retire_native_compile(
                    "Open sources changed while compiling; run the current revisions again",
                );
            }
            return;
        }
        let Some(i) = self.editor.index_of(tab_id) else {
            if run {
                self.retire_native_compile("Program tab closed while compiling");
            }
            return;
        };
        let tab = &mut self.editor.tabs[i];
        if tab.revision() != revision {
            if run {
                self.retire_native_compile(
                    "Source changed while compiling; run the current revision again",
                );
            }
            return;
        }
        if !run {
            Self::set_analysis(tab, revision, analysis.items, analysis.failure);
            self.rebuild_problems();
            self.state.status_message = format!(
                "Compile: {} error(s), {} warning(s)",
                self.problems.error_count(),
                self.problems.warning_count()
            );
            return;
        }
        let errors = analysis.error_count();
        let failure = analysis.failure.clone();
        let program = analysis.program;
        Self::set_analysis(tab, revision, analysis.items, analysis.failure);
        self.mark_requested(tab_id, revision);
        self.runtime_problems.clear();
        self.rebuild_problems();

        let program = match (program, failure) {
            (Some(p), None) => p,
            (_, failure) => {
                // Never fall back to an earlier program: drop the finished
                // worker so its outcome is not reported again.
                let _ = self.controller.join_current();
                self.state.vm_state = crate::ide::VmExecutionState::Idle;
                self.state.step_count = 0;
                self.state.elapsed_time = Duration::ZERO;
                let msg = match failure {
                    Some(f) => format!("Run blocked: {f}"),
                    None => {
                        format!("Run blocked: {errors} compile error(s); fix them and run again")
                    }
                };
                self.console.print_error(&msg);
                self.retire_native_compile(&msg);
                self.state.active_dock_tab = DockTab::Problems;
                self.state.show_bottom_dock = true;
                let first = self.editor.tabs[i]
                    .current_diagnostics()
                    .iter()
                    .find(|d| d.severity == ppl_syntax::Severity::Error)
                    .map(|d| (d.line, d.col));
                if let Some((line, col)) = first {
                    self.editor.tabs[i].goto_line(line, col);
                }
                return;
            }
        };
        let entry = match program.pick_entry(run_entry.as_deref()) {
            Ok(e) => e,
            Err(msg) => {
                self.console.print_error(&msg);
                self.retire_native_compile(&msg);
                return;
            }
        };

        let home_origin = matches!(
            self.state.native.operation,
            Some(NativeOperation::Program {
                home_expression: Some(_),
                ..
            })
        );
        let result = self.controller.start_compiled_with_catalog(
            &namespace,
            program,
            &file,
            &entry,
            run_args.as_deref(),
            debug,
            stop_at_entry,
            max_steps,
            home_origin,
            (catalog.sources.len() > 1).then(|| std::sync::Arc::new(catalog.sources.clone())),
        );
        match result {
            crate::ide::execution::RunStart::Started => {
                self.running = Some(RunningProgram {
                    namespace,
                    catalog,
                    tab: tab_id,
                    revision,
                    file,
                });
                self.state.vm_state = crate::ide::VmExecutionState::Running;
                self.state.paused_line = 0;
                self.state.status_message = if debug {
                    "Debug session started; paused at first statement".to_string()
                } else {
                    format!("Running {entry}...")
                };
                self.console.print_diagnostic(if debug {
                    "--- Debug session started ---"
                } else {
                    "--- Run started ---"
                });
                self.state.active_dock_tab = DockTab::Output;
                self.state.show_bottom_dock = true;
            }
            crate::ide::execution::RunStart::AlreadyRunning => {
                self.state.status_message = "A program is already running".to_string();
            }
        }
    }

    /// Drops a pending native compile. Its revision was marked as requested,
    /// so hand it back to the background worker rather than leaving the tab
    /// "Analysing…" until the next edit.
    fn cancel_native_compile(&mut self) {
        let Some(job) = self.native_compile.take() else {
            return;
        };
        if let Some(req) = self.diag_requests.get_mut(&job.tab) {
            if req.requested == job.revision {
                req.requested = 0;
            }
        }
    }

    /// Records that `revision` of `tab` has been (or is being) analysed, so
    /// the background worker does not compile it again.
    fn mark_requested(&mut self, tab: TabId, revision: u64) {
        let req = self.diag_requests.entry(tab).or_insert(DiagRequest {
            requested: 0,
            seen: 0,
            seen_at: Instant::now(),
        });
        req.requested = revision;
        req.seen = revision;
    }

    /// Stores a compiler result for `revision`; ignored unless that is
    /// still the tab's current revision.
    fn set_analysis(
        tab: &mut EditorTab,
        revision: u64,
        mut items: Vec<DiagnosticItem>,
        failure: Option<String>,
    ) -> bool {
        if tab.revision() != revision {
            return false;
        }
        for item in &mut items {
            item.tab = Some(tab.id);
            item.file = tab.title.clone();
        }
        items.sort_by_key(|i| (i.line, i.col));
        tab.analysis = Some(crate::ide::editor::TabAnalysis {
            revision,
            items,
            failure,
        });
        true
    }

    /// The compiler's verdict on tab `i`'s current text.
    pub(crate) fn analysis_state(&mut self, i: usize) -> AnalysisState {
        let tab = &mut self.editor.tabs[i];
        let revision = tab.revision();
        if let Some(a) = tab.current_analysis() {
            if let Some(f) = &a.failure {
                return AnalysisState::AnalysisFailed(f.clone());
            }
            let count = |sev| a.items.iter().filter(|d| d.severity == sev).count();
            let (errors, warnings) = (
                count(ppl_syntax::Severity::Error),
                count(ppl_syntax::Severity::Warning),
            );
            return match (errors, warnings) {
                (0, 0) => AnalysisState::Valid,
                (0, w) => AnalysisState::ValidWithWarnings(w),
                (errors, warnings) => AnalysisState::Invalid { errors, warnings },
            };
        }
        match self.diag_requests.get(&tab.id) {
            Some(r) if r.requested == revision => AnalysisState::Analyzing,
            Some(_) => AnalysisState::Queued,
            None => AnalysisState::NotAnalyzed,
        }
    }

    /// Updates the per-file analysis status (Problems header, status bar).
    fn refresh_analysis_status(&mut self) {
        let mut pending = Vec::new();
        let mut failures = Vec::new();
        for i in 0..self.editor.tabs.len() {
            let state = self.analysis_state(i);
            let title = self.editor.tabs[i].title.clone();
            match &state {
                AnalysisState::AnalysisFailed(f) => failures.push((title, f.clone())),
                s if !s.is_settled() => pending.push(title),
                _ => {}
            }
            if i == self.editor.active_tab_index {
                self.state.analysis = state;
                self.state.encoding_label = self.editor.tabs[i].format.label();
                self.state.firmware_verdict =
                    self.editor.tabs[i]
                        .current_firmware()
                        .map(|f| match &f.failure {
                            Some(_) => ("Firmware: no verdict".to_string(), true),
                            None if f.items.is_empty() => {
                                ("Firmware: Check passed".to_string(), false)
                            }
                            None => (format!("Firmware: {} error(s)", f.items.len()), true),
                        });
            }
        }
        if self.editor.tabs.is_empty() {
            self.state.analysis = AnalysisState::NotAnalyzed;
            self.state.firmware_verdict = None;
        }
        self.problems.pending = pending;
        self.problems.failures = failures;
    }

    /// Rebuilds the Problems list from every open tab's current analysis
    /// plus runtime errors of runs whose source is still unchanged.
    fn rebuild_problems(&mut self) {
        let mut items: Vec<DiagnosticItem> = Vec::new();
        for t in self.editor.tabs.iter_mut() {
            items.extend(t.current_diagnostics().iter().cloned());
        }
        let current: Vec<(TabId, u64)> = self
            .editor
            .tabs
            .iter_mut()
            .map(|t| (t.id, t.revision()))
            .collect();
        items.extend(
            self.runtime_problems
                .iter()
                .filter(|(p, rev)| p.tab.is_none_or(|id| current.contains(&(id, *rev))))
                .map(|(p, _)| p.clone()),
        );
        let mut firmware_passed = Vec::new();
        for t in self.editor.tabs.iter_mut() {
            if let Some(f) = t.current_firmware() {
                items.extend(f.items.iter().cloned());
                if f.items.is_empty() && f.failure.is_none() {
                    firmware_passed.push(t.title.clone());
                }
            }
        }
        self.problems.set_diagnostics(items);
        self.problems.firmware_passed = firmware_passed;
        self.problems.active_tab_index = self.editor.active_tab_index;
        self.problems_key = current;
        self.refresh_analysis_status();
    }

    /// Runs an Edit-menu command by focusing the editor and replaying the
    /// equivalent input this frame, so menu and keyboard behave identically.
    fn apply_edit_command(&mut self, ctx: &egui::Context, cmd: crate::ide::EditCommand) {
        use crate::ide::EditCommand as E;
        use egui::{Event, Key, Modifiers};
        let Some(tab) = self.editor.active_tab() else {
            return;
        };
        if tab.debug_source.is_some() && !matches!(cmd, E::Copy | E::SelectAll) {
            self.state.status_message = "Debug source snapshots are read-only".into();
            return;
        }
        ctx.memory_mut(|m| m.request_focus(crate::ide::editor::view::edit_id(tab.id)));
        let key = |key: Key, modifiers: Modifiers| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let event = match cmd {
            E::Undo => key(Key::Z, Modifiers::COMMAND),
            E::Redo => key(Key::Y, Modifiers::COMMAND),
            E::Cut => Event::Cut,
            E::Copy => Event::Copy,
            E::SelectAll => key(Key::A, Modifiers::COMMAND),
            E::Indent => key(Key::Tab, Modifiers::NONE),
            E::Outdent => key(Key::Tab, Modifiers::SHIFT),
            E::ToggleComment => key(Key::Slash, Modifiers::COMMAND),
            E::TriggerCompletion => key(Key::Space, Modifiers::COMMAND),
            E::Paste => {
                // The platform delivers the clipboard as an Event::Paste.
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                return;
            }
        };
        ctx.input_mut(|i| i.events.push(event));
    }

    /// Live diagnostics: applies finished checks and queues a check of the
    /// active buffer once it has been unchanged for a short quiet period.
    fn schedule_diagnostics(&mut self, ctx: &egui::Context) {
        self.refresh_native_sources();
        let mut changed = false;
        for result in self.diagnostics.poll() {
            if result
                .catalog_generation
                .is_some_and(|generation| generation != self.native_catalog.generation)
            {
                continue;
            }
            // Results for closed tabs or older revisions are superseded.
            if let Some(i) = self.editor.index_of(result.tab) {
                changed |= Self::set_analysis(
                    &mut self.editor.tabs[i],
                    result.revision,
                    result.items,
                    result.failure,
                );
            }
        }

        // Every open tab is kept checked, so Problems covers all of them.
        // The tab being edited waits for a quiet period; others (and tabs
        // never checked) are queued at once.
        let active = self.editor.active_tab_index;
        let now = Instant::now();
        for (i, tab) in self.editor.tabs.iter_mut().enumerate() {
            let revision = tab.revision();
            let req = self.diag_requests.entry(tab.id).or_insert(DiagRequest {
                requested: 0,
                seen: 0,
                seen_at: now,
            });
            if req.requested == revision {
                continue;
            }
            if req.seen != revision {
                req.seen = revision;
                req.seen_at = now;
            }
            let waited = now.duration_since(req.seen_at);
            if i != active || req.requested == 0 || waited >= DIAGNOSTICS_DEBOUNCE {
                self.diagnostics.request_catalog(
                    tab.id,
                    revision,
                    Self::native_namespace(tab),
                    self.native_catalog.clone(),
                );
                req.requested = revision;
            } else {
                ctx.request_repaint_after(DIAGNOSTICS_DEBOUNCE - waited);
            }
        }

        // Closed tabs drop out of the list; any edit hides the edited tab's
        // old diagnostics at once (they no longer match its text).
        let key: Vec<(TabId, u64)> = self
            .editor
            .tabs
            .iter_mut()
            .map(|t| (t.id, t.revision()))
            .collect();
        self.diag_requests
            .retain(|id, _| key.iter().any(|(k, _)| k == id));
        if changed || key != self.problems_key {
            self.rebuild_problems();
        } else {
            self.refresh_analysis_status();
        }
    }

    /// Drains worker terminal output, outcomes, and debugger pauses into the UI.
    fn poll_execution(&mut self) {
        if self.poll_native_catalog_task() {
            return;
        }
        if self.poll_native_user_key() {
            return;
        }
        if self.native_stopping {
            if self.controller.worker_alive() {
                return;
            }
            let observed = self.controller.outcome();
            let natural = matches!(&observed, Some(WorkerOutcome::Success { .. }))
                || matches!(&observed,Some(WorkerOutcome::Error(error)) if error.kind!=ppl_vm::ErrorKind::Interrupted);
            let stopped_outcome = if natural {
                observed
            } else {
                self.controller.join_current()
            };
            self.finish_native_stop(stopped_outcome);
            self.native_stopping = false;
            if let Some(ctx) = self.native_restart.take() {
                self.begin_native_compile(true, false, false, &ctx);
            }
        }
        self.poll_native_compile();
        if self.native_compile.as_ref().is_some_and(|j| j.run) {
            return;
        }
        // Terminal output -> console.
        for line in self.controller.drain_terminal() {
            self.console.print_output(line);
        }

        // A dismissed result remains available as evidence but must not reopen
        // its output or duplicate its completion banner on the next UI poll.
        if self.state.native.outcome_handled {
            return;
        }

        // Worker outcome.
        if self.controller.worker_alive() {
            // Still executing.
        } else if let Some(outcome) = self.controller.outcome() {
            if !matches!(
                self.state.vm_state,
                crate::ide::VmExecutionState::Terminated | crate::ide::VmExecutionState::Error(_)
            ) {
                match outcome {
                    WorkerOutcome::Success {
                        value_str,
                        steps,
                        elapsed,
                    } => {
                        self.state.vm_state = crate::ide::VmExecutionState::Terminated;
                        self.state.step_count = steps;
                        self.state.elapsed_time = elapsed;
                        self.console.print_diagnostic(format!(
                            "--- Program finished: returned {value_str} ({steps} steps) ---"
                        ));
                        self.state.status_message = "Program finished".to_string();
                        self.complete_native_operation(Some(value_str), None);
                    }
                    WorkerOutcome::Error(e) => {
                        let msg = e.to_string();
                        if let Some(run) = &self.running {
                            let source = e
                                .trace
                                .first()
                                .and_then(|frame| frame.module.as_ref())
                                .and_then(|identity| {
                                    run.catalog
                                        .sources
                                        .get(&identity.name)
                                        .filter(|m| m.identity.revision == identity.revision)
                                        .map(|m| (identity, m))
                                });
                            let (file, tab, revision) = if let Some((identity, module)) = source {
                                let (tab, revision, title) = &run.catalog.tabs[&identity.name];
                                (
                                    ppl_syntax::SourceFile::new(title, &module.source),
                                    *tab,
                                    *revision,
                                )
                            } else {
                                (run.file.clone(), run.tab, run.revision)
                            };
                            let mut item = DiagnosticItem::runtime(&e, &file);
                            item.tab = Some(tab);
                            if let Some(i) = self.editor.index_of(tab) {
                                item.file = self.editor.tabs[i].title.clone();
                            }
                            self.runtime_problems = vec![(item, revision)];
                            self.rebuild_problems();
                        }
                        self.state.vm_state = crate::ide::VmExecutionState::Error(msg.clone());
                        self.console.print_error(&msg);
                        self.state.status_message = "Runtime error".to_string();
                        self.state.active_dock_tab = DockTab::Problems;
                        self.complete_native_operation(None, Some(msg));
                    }
                }
            }
        } else if !matches!(
            self.state.vm_state,
            crate::ide::VmExecutionState::Idle | crate::ide::VmExecutionState::Error(_)
        ) {
            // Stopped / cancelled without an outcome.
            self.state.vm_state = crate::ide::VmExecutionState::Idle;
            self.state.paused_line = 0;
        }

        // Debugger pauses.
        let pause_gen = self
            .controller
            .bridge
            .pause_generation
            .load(std::sync::atomic::Ordering::SeqCst);
        let paused_line = self.controller.paused_line();
        if !self.controller.worker_alive() {
            self.debugger.set_snapshot(None);
            self.state.paused_line = 0;
            self.state.paused_tab = None;
        }
        if pause_gen != self.last_pause_gen {
            self.last_pause_gen = pause_gen;
            if paused_line != 0 {
                self.debugger
                    .set_snapshot(self.controller.bridge.take_pause_snapshot());
                self.state.paused_line = paused_line;
                self.select_debug_frame(0, true);
                self.state.vm_state = crate::ide::VmExecutionState::Paused;
                self.state.status_message = format!("Paused at line {paused_line}");
                self.state.active_dock_tab = DockTab::Variables;
                self.state.show_bottom_dock = true;
            }
        } else if paused_line == 0
            && matches!(self.state.vm_state, crate::ide::VmExecutionState::Paused)
        {
            // Resumed.
            self.state.vm_state = crate::ide::VmExecutionState::Running;
            self.state.paused_line = 0;
            self.debugger.set_snapshot(None);
            self.state.status_message = "Continuing...".to_string();
        }
        // Editing or closing the executing source must not leave an execution
        // arrow on a different revision, even before the next VM pause.
        if paused_line != 0
            && let Some(snapshot) = &self.debugger.snapshot
        {
            let changed = self
                .state
                .paused_tab
                .and_then(|id| self.editor.index_of(id))
                .is_none_or(|index| {
                    let tab = &self.editor.tabs[index];
                    let identity = snapshot.source.as_ref();
                    identity.is_some_and(|id| {
                        self.running
                            .as_ref()
                            .and_then(|run| run.catalog.sources.get(&id.name))
                            .is_none_or(|module| module.source != tab.content)
                    }) && tab.debug_source.as_ref() != identity
                });
            if changed {
                self.select_debug_frame(0, true);
            }
        }
    }

    /// Navigate only to the captured revision. Edited/closed tabs get an immutable snapshot.
    fn select_debug_frame(&mut self, index: usize, mark_pause: bool) {
        let Some(frame) = self
            .debugger
            .snapshot
            .as_ref()
            .and_then(|s| s.frames.get(index))
            .cloned()
        else {
            return;
        };
        let Some(run) = &self.running else {
            return;
        };
        let identity = frame
            .source
            .clone()
            .unwrap_or_else(|| ppl_vm::SourceIdentity::new(&run.namespace, run.file.text.clone()));
        let Some(module) = run
            .catalog
            .sources
            .get(&identity.name)
            .filter(|module| module.identity == identity)
        else {
            return;
        };
        let original = run
            .catalog
            .tabs
            .get(&identity.name)
            .and_then(|(tab, _, _)| self.editor.index_of(*tab))
            .filter(|&i| self.editor.tabs[i].content == module.source);
        let index = original
            .or_else(|| {
                self.editor
                    .tabs
                    .iter()
                    .position(|tab| tab.debug_source.as_ref() == Some(&identity))
            })
            .unwrap_or_else(|| {
                let title = run
                    .catalog
                    .tabs
                    .get(&identity.name)
                    .map_or(identity.name.as_str(), |(_, _, title)| title.as_str());
                let mut tab = EditorTab::new(format!("{title} [debug snapshot]"), &module.source);
                tab.debug_source = Some(identity);
                self.editor.open_tab(tab);
                self.editor.active_tab_index
            });
        self.editor.active_tab_index = index;
        let tab = &mut self.editor.tabs[index];
        tab.goto_line(frame.line, frame.col);
        self.state.cursor_line = frame.line;
        self.state.cursor_col = frame.col;
        if mark_pause {
            self.state.paused_tab = Some(tab.id);
        }
    }

    /// Identifies the Native view, including GUI-only output dismissal.
    pub(super) fn native_display_generation(&self) -> u64 {
        self.controller
            .shared
            .screen_generation
            .load(std::sync::atomic::Ordering::Acquire)
            .wrapping_add(self.state.native.view_generation)
    }

    pub(super) fn native_display_frame(&self) -> (ppl_graphics::Grob, u64) {
        if !self.state.native.sleeping
            && let Some(problem) = self.native_fonts.problem_screen()
        {
            return (problem, self.native_display_generation());
        }
        let screen = self
            .controller
            .shared
            .screen
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        (
            self.state.native.screen().unwrap_or_else(|| screen.clone()),
            self.native_display_generation(),
        )
    }

    /// Updates the LCD from the current selected-engine view.
    fn update_display_texture(&mut self, ctx: &egui::Context) {
        self.display.set_smooth(self.state.smooth_display);
        if self.state.firmware_backend {
            let Some(f) = &self.firmware else {
                // Switched off: the LCD is dark.
                self.display.texture = None;
                return;
            };
            // A replacement session numbers its frames from 1 again.
            if f.session_id != self.display_session {
                self.display_session = f.session_id;
                self.display.texture = None;
                self.display.last_generation = u64::MAX;
            }
            if let Some(frame) = f.latest.lock().unwrap().clone() {
                self.display
                    .update_xrgb(ctx, &frame.pixels, frame.generation);
            }
            return;
        }
        self.display.set_smooth(self.state.smooth_display);
        let screen_gen = self.native_display_generation();
        if self.display.last_generation == screen_gen && self.display.texture.is_some() {
            return;
        }
        let (grob, screen_gen) = self.native_display_frame();
        self.display.update_from_grob(ctx, &grob, screen_gen);
    }

    pub fn handle_action(&mut self, action: IdeAction, _ctx: &egui::Context) {
        match action {
            IdeAction::NewProgram => {
                let raw_name = self.dialogs.new_prog_name.trim();
                let prog_name = if raw_name.is_empty() {
                    "UNTITLED".to_string()
                } else {
                    raw_name.to_string()
                };
                let export_name = prog_name
                    .strip_suffix(".ppl")
                    .or_else(|| prog_name.strip_suffix(".hpprgm"))
                    .unwrap_or(&prog_name)
                    .to_string();
                let file_name = if prog_name.ends_with(".ppl") || prog_name.ends_with(".hpprgm") {
                    prog_name.clone()
                } else {
                    format!("{prog_name}.ppl")
                };
                let template = format!("EXPORT {export_name}()\nBEGIN\n  \nEND;\n");
                self.editor.new_tab(file_name, template);
                self.state.status_message = format!("Created new program {export_name}");
                self.dialogs.new_prog_name = "MYPROG".to_string();
            }
            IdeAction::OpenFile(path_opt) => {
                if let Some(path) = path_opt {
                    self.open_file(path);
                } else if let Some(file) = rfd::FileDialog::new()
                    .add_filter("PPL Program", &["hpprgm", "ppl", "txt"])
                    .pick_file()
                {
                    self.open_file(file);
                }
            }
            IdeAction::SaveActiveFile => {
                // Untitled programs and binary containers need a new name.
                if let Err(SaveError::NoPath | SaveError::Container) = self.save_active_tab(None) {
                    self.save_active_tab_as();
                }
            }
            IdeAction::SaveActiveFileAs => self.save_active_tab_as(),
            IdeAction::CloseActiveTab => {
                if self.editor.active_tab_modified() {
                    self.dialogs.show_confirm_close = true;
                } else {
                    self.editor.close_tab(self.editor.active_tab_index);
                }
            }
            IdeAction::RunProgram if self.runs_on_firmware() => {
                self.show_firmware_for_run(_ctx);
                self.request_firmware(true, _ctx)
            }
            IdeAction::ManagePrograms => {
                self.program_manager.open = true;
            }
            IdeAction::SendToCalculator
            | IdeAction::ShowCalculatorStatus
            | IdeAction::ListCalculatorPrograms
            | IdeAction::OpenFromCalculator(_)
            | IdeAction::CompareScreens
            | IdeAction::OpenFolder => self.handle_device_action(action, _ctx),
            IdeAction::CheckSyntax if self.runs_on_firmware() => {
                // A fresh checker, not the live session: the session must
                // first load the source through its loader program, which
                // measured slower (about 10 s against 7 s); boot is only
                // 0.6 s of a fresh Check. A session Run still reports its
                // compile verdict to Problems.
                self.request_checked_source(_ctx);
                self.state.active_dock_tab = DockTab::Problems;
                self.state.show_bottom_dock = true;
            }
            IdeAction::StartDebugging
            | IdeAction::StepInto
            | IdeAction::StepOver
            | IdeAction::StepOut
            | IdeAction::ContinueExecution
                if self.runs_on_firmware() =>
            {
                self.state.status_message =
                    "Firmware stepping is not supported; run on Native PPL to debug".into();
            }
            IdeAction::StopProgram if self.stops_firmware_program() => {
                if let Some(f) = &self.firmware {
                    self.firmware_stop_requested = !self.firmware_runs.is_empty();
                    f.send(ppl_engine::session::Command::Stop);
                }
            }
            IdeAction::RestartProgram if self.runs_on_firmware() => {
                self.show_firmware_for_run(_ctx);
                self.request_firmware(true, _ctx)
            }
            IdeAction::RunProgram if self.cas_task.is_some() || self.model_task.is_some() => {
                self.state.status_message = "Calculator is busy".into();
            }
            IdeAction::RunProgram => {
                self.borrow_screen_for_native_run(_ctx);
                if self.state.vm_state == crate::ide::VmExecutionState::Paused {
                    self.handle_action(IdeAction::ContinueExecution, _ctx);
                } else {
                    self.run_source(false, false, _ctx);
                }
            }
            IdeAction::StopProgram => {
                if !self.controller.worker_alive()
                    && self.native_compile.is_none()
                    && self.explicit_check.is_none()
                    && self.state.native.operation.is_none()
                    && !matches!(
                        self.state.vm_state,
                        crate::ide::VmExecutionState::Running
                            | crate::ide::VmExecutionState::Paused
                    )
                {
                    self.release_native_input();
                    self.state.status_message = "No program is running".into();
                    return;
                }

                self.cancel_native_compile();
                // A pending firmware Check stops too (dropping it cancels),
                // as Stop does for the firmware session.
                if self.explicit_check.take().is_some() {
                    self.console.print_diagnostic("Firmware Check cancelled");
                }
                self.native_restart = None;
                self.native_stopping = true;
                self.controller.stop();
                self.state.vm_state = crate::ide::VmExecutionState::Idle;
                self.state.paused_line = 0;
                self.debugger.set_snapshot(None);
                self.console
                    .print_diagnostic("--- Stop requested by user ---");
                self.state.status_message = "Stopped".into();
            }
            IdeAction::DismissOutput => {
                self.route_native_press(KeyPress::code(crate::keymap::KEY_ESC), "button", _ctx)
            }
            IdeAction::NativeHome | IdeAction::NativeCatalog => {
                if !self.state.firmware_backend
                    && !self.controller.running()
                    && self.native_compile.is_none()
                {
                    if matches!(action, IdeAction::NativeHome) {
                        self.switch_native_environment(false, _ctx);
                        return;
                    }
                    self.refresh_native_catalog();
                    self.state.native.outcome_handled = true;
                    self.set_native_view(
                        if matches!(action, IdeAction::NativeHome) {
                            NativeView::Home
                        } else {
                            NativeView::Catalog
                        },
                        _ctx,
                    );
                }
            }
            IdeAction::NativeSubmit => self.submit_native_home(_ctx),
            IdeAction::NativeRunSelected => self.run_native_selected(_ctx),
            IdeAction::StartDebugging | IdeAction::RestartProgram
                if self.cas_task.is_some() || self.model_task.is_some() =>
            {
                self.state.status_message = "Calculator is busy".into();
            }
            IdeAction::RestartProgram => {
                self.borrow_screen_for_native_run(_ctx);
                self.cancel_native_compile();
                self.native_restart = Some(_ctx.clone());
                self.native_stopping = true;
                self.controller.stop();
                self.state.vm_state = crate::ide::VmExecutionState::Running;
                self.state.paused_line = 0;
                self.debugger.set_snapshot(None);
                self.state.status_message = "Restarting…".into();
            }
            IdeAction::StartDebugging => {
                self.borrow_screen_for_native_run(_ctx);
                self.run_source(true, true, _ctx);
            }
            IdeAction::ContinueExecution => {
                if self.controller.paused() {
                    self.controller
                        .bridge
                        .post_command(crate::ide::execution::DebugCommand::Continue);
                } else {
                    self.state.status_message = "Not paused".to_string();
                }
            }
            IdeAction::StepInto => {
                self.controller
                    .bridge
                    .post_command(crate::ide::execution::DebugCommand::StepInto);
            }
            IdeAction::StepOver => {
                self.controller
                    .bridge
                    .post_command(crate::ide::execution::DebugCommand::StepOver);
            }
            IdeAction::StepOut => {
                self.controller
                    .bridge
                    .post_command(crate::ide::execution::DebugCommand::StepOut);
            }
            IdeAction::SelectDebugFrame(index) => {
                self.debugger.selected_frame_index = index;
                self.select_debug_frame(index, false);
            }
            IdeAction::ToggleBreakpoint(line) => {
                if let Some(tab) = self.editor.active_tab_mut() {
                    if !tab.breakpoints.remove(&line) {
                        tab.breakpoints.insert(line);
                        self.state.status_message = format!("Breakpoint set at line {line}");
                    } else {
                        self.state.status_message = format!("Breakpoint removed at line {line}");
                    }
                    let identity = tab.debug_source.clone().unwrap_or_else(|| {
                        ppl_vm::SourceIdentity::new(
                            Self::native_namespace(tab),
                            tab.content.clone(),
                        )
                    });
                    self.controller
                        .bridge
                        .source_breakpoints
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(identity, tab.breakpoints.clone());
                    self.controller.bridge.set_breakpoints(&tab.breakpoints);
                }
            }
            IdeAction::CheckSyntax => {
                self.request_checked_source(_ctx);
                self.begin_native_compile(false, false, false, _ctx);
                self.state.active_dock_tab = DockTab::Problems;
                self.state.show_bottom_dock = true;
                self.state.status_message = "Compiling current source…".into();
            }
            IdeAction::FormatSource => {
                self.state.status_message =
                    "Source formatting is not available in this version".to_string();
            }
            IdeAction::ToggleExplorer => {
                self.state.show_explorer = !self.state.show_explorer;
            }
            IdeAction::ToggleCalculator => {
                if self.state.calc_window.detached {
                    self.dock_calculator();
                } else {
                    self.state.show_calculator = !self.state.show_calculator;
                }
            }
            IdeAction::DetachCalculator(detach) => {
                if detach {
                    self.detach_calculator();
                } else {
                    self.dock_calculator();
                }
            }
            IdeAction::SetCalculatorZoom(percent) => {
                self.state.calc_window.zoom = f32::from(percent) / 100.0;
            }
            IdeAction::ToggleIdeWindow => {
                if self.presentation == Presentation::Calculator {
                    self.ide_window_open = !self.ide_window_open;
                }
            }
            IdeAction::ToggleBottomDock => {
                self.state.show_bottom_dock = !self.state.show_bottom_dock;
            }
            IdeAction::ToggleStatusBar => {
                self.state.show_status_bar = !self.state.show_status_bar;
            }
            IdeAction::SetLayout(mode) => {
                self.keypad.release(&mut self.state);
                self.controller.shared.clear_held_keys();
                if let Some(f) = &self.firmware {
                    f.send(ppl_engine::session::Command::ReleaseAll);
                }
                self.state.clear_held_keys();
                if self.state.layout != mode {
                    if self.state.layout != crate::ide::layout::WorkspaceLayout::Calculator {
                        self.state.previous_layout = self.state.layout;
                    }
                    self.state.layout = mode;
                }
                self.state.calc_input_focus = false;
            }
            IdeAction::SetCalculatorMode(mode) => {
                self.keypad.release(&mut self.state);
                self.state.calculator_mode = mode;
                self.state.show_calculator = true;
            }
            IdeAction::SelectBackend(_) if self.cas_task.is_some() || self.model_task.is_some() => {
                self.state.status_message =
                    "Stop the current calculation before changing the engine".into();
            }
            IdeAction::SelectBackend(firmware) => {
                if !self.state.firmware_backend {
                    self.native_vm_state = self.state.vm_state.clone();
                }
                self.controller.shared.clear_held_keys();
                self.state.clear_held_keys();
                if let Some(f) = &self.firmware {
                    f.send(ppl_engine::session::Command::ReleaseAll);
                }
                self.state.firmware_backend = firmware;
                self.state.vm_state = if firmware {
                    self.firmware_state.clone()
                } else {
                    self.native_vm_state.clone()
                };
                self.display.texture = None;
                self.last_touch = None;
                if firmware {
                    self.ensure_firmware(_ctx);
                }
                self.display.last_generation = u64::MAX;
            }
            IdeAction::ChooseEngine(choice) => {
                if self.cas_task.is_some() || self.model_task.is_some() {
                    self.state.status_message =
                        "Stop the current calculation before changing the engine".into();
                } else {
                    self.state.engine_choice = choice;
                    let preflight = self.engine_preflight();
                    self.start_engine(choice, preflight, _ctx);
                }
            }
            IdeAction::DismissEngineNotice => self.state.engine_notice = None,
            IdeAction::SetRunTarget(firmware) => self.state.run_on_firmware = firmware,
            IdeAction::ReturnToFirmware => self.return_to_firmware(_ctx),
            IdeAction::FirmwareStart => self.power_on_firmware(_ctx),
            IdeAction::FirmwarePowerOff => self.sleep_firmware(),
            IdeAction::FirmwareShutDown => self.shut_down_firmware(),
            IdeAction::FirmwareRestart => self.restart_firmware(_ctx),
            IdeAction::FirmwareSaveLive => self.save_firmware_live(),
            IdeAction::FirmwareResumeLive => self.resume_firmware_live(_ctx),
            IdeAction::FirmwareEnvironmentApply => self.apply_firmware_environment(),
            IdeAction::ImportToCalculator => self.import_to_calculator(_ctx),
            IdeAction::FirmwareReset => self.dialogs.show_confirm_reset = true,
            IdeAction::FirmwareResetConfirmed => self.reset_firmware_memory(_ctx),
            IdeAction::ShowShortcuts => {
                self.dialogs.show_shortcuts = true;
            }
            IdeAction::ResetLayout => {
                self.state.reset_layout();
            }
            IdeAction::ShowResearchDiagnostics => {
                self.dialogs.research.open = true;
            }
            IdeAction::ShowAboutDialog => {
                self.dialogs.show_about = true;
            }
            IdeAction::ShowDiagnostics => {
                self.dialogs.diagnostics.open = true;
            }
            IdeAction::ShowSettingsDialog => {
                self.dialogs.show_settings = true;
            }
            IdeAction::ShowNewProgramDialog => {
                self.dialogs.show_new_program = true;
            }
            IdeAction::ShowGoToLineDialog => {
                self.dialogs.show_go_to_line = true;
            }
            IdeAction::ShowFind => self.editor.open_find(_ctx, false),
            IdeAction::ShowFindReplaceDialog => self.editor.open_find(_ctx, true),
            IdeAction::Edit(cmd) => self.apply_edit_command(_ctx, cmd),
            IdeAction::ShowRunConfigDialog => self.open_run_config(),
            IdeAction::ZoomEditorFont(delta) => {
                let size = &mut self.state.editor_font_size;
                let range = crate::ide::EDITOR_FONT_RANGE;
                if delta == 0 {
                    *size = crate::ide::syntax::CodeStyle::DEFAULT_FONT_SIZE;
                } else {
                    *size = (*size + delta as f32).clamp(*range.start(), *range.end());
                }
                self.state.status_message = format!("Editor font size {}", *size);
            }
            IdeAction::TakeScreenshot => {
                if let Some(file) = rfd::FileDialog::new()
                    .add_filter("PNG Image", &["png"])
                    .set_file_name("screenshot.png")
                    .save_file()
                {
                    if !self.state.firmware_backend && self.native_tools.page.is_some() {
                        self.request_composed_lcd(
                            crate::ide::native_lcd_capture::CaptureAction::Save {
                                path: file,
                                automation_step: None,
                            },
                            _ctx,
                        );
                        return;
                    }
                    let Some((grob, _)) = self.capture_compare_frame() else {
                        self.state.status_message =
                            "No current frame from the selected engine".into();
                        return;
                    };
                    match grob.save_png(&file) {
                        Ok(()) => {
                            self.state.status_message =
                                format!("Screenshot saved to {}", file.display());
                        }
                        Err(e) => {
                            self.state.status_message = format!("Screenshot failed: {e}");
                        }
                    }
                }
            }
            IdeAction::NavigateToLocation { tab, line, col } => {
                if let Some(i) = tab.and_then(|id| self.editor.index_of(id)) {
                    self.editor.active_tab_index = i;
                }
                if let Some(tab) = self.editor.active_tab_mut() {
                    tab.goto_line(line, col);
                }
                self.state.cursor_line = line;
                self.state.cursor_col = col;
                self.state.calc_input_focus = false;
                self.state.status_message = format!("Jumped to line {line}, col {col}");
            }
        }
    }
}

impl eframe::App for IdeDesktopApp {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        crate::ide::automation::inject_raw_input(self, input);
        if std::env::var_os("PPL_IDE_INPUT_TRACE").is_some()
            && input.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key { .. }
                        | egui::Event::Text(_)
                        | egui::Event::PointerButton { .. }
                        | egui::Event::WindowFocused(_)
                )
            })
        {
            self.state.native.record(serde_json::json!({
                "action":"host_input_batch", "focused":input.focused,
                "automation_active":self.automation.is_some(),
                "events":format!("{:?}", input.events),
            }));
        }
    }
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let p = self.state.to_persistent();
        if let Ok(json) = serde_json::to_string(&p) {
            storage.set_string(PANEL_STATE_KEY, json.clone());
            storage.flush();
        }
        if let Some(path) = default_layout_config_path() {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(json) = serde_json::to_string_pretty(&p) {
                let temporary = path.with_extension("json.tmp");
                if std::fs::write(&temporary, json).is_ok() {
                    let _ = std::fs::rename(temporary, path);
                }
            }
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.run_frame(ctx);
    }

    /// Transparent, so a calculator window shows only the drawn body; the
    /// IDE's panels cover their whole window.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let Some(gl) = gl {
            self.native_tools.release_statistics_cursor_overlay(gl);
        }
        // Stop the worker on the way out (the handle's Drop also interrupts).
        self.stop_calculator_tasks();
        self.controller.join_current();
        self.persist_native_ui();
        if let Some(profile) = self.controller.native_profile() {
            if let Err(error) = profile.flush() {
                tracing::warn!("Native profile save failed: {error}");
            }
        }
        self.controller.reap_async();
        // Wait (bounded) for the firmware helpers, so none outlives the IDE.
        for client in [self.firmware.take(), self.firmware_retired.take()]
            .into_iter()
            .flatten()
        {
            client.shutdown(crate::ide::firmware::SHUTDOWN_LIMIT);
        }
    }
}

impl IdeDesktopApp {
    /// One frame of the application: what the window runs on every update,
    /// and what the windowless parity driver runs.
    pub(crate) fn run_frame(&mut self, ctx: &egui::Context) {
        crate::crash_context::refresh(self);
        self.refresh_native_fonts(ctx);
        self.native_fonts
            .retry_after_edit(self.state.native.view_generation);
        if let Some(fonts) = self.native_fonts.selected.clone() {
            if let Err(error) =
                ppl_graphics::text::with_prime_fonts(fonts, || self.update_frame(ctx))
            {
                self.state.native.touch_view();
                self.native_fonts
                    .render_failed(error.to_string(), self.state.native.view_generation);
                self.display.texture = None;
                ctx.request_repaint();
            }
        } else {
            self.update_frame(ctx);
        }
        self.show_native_font_problem(ctx);
    }

    /// The IDE's window opens transparent so that a detached calculator can
    /// be (see `launch_ide_with`). On macOS winit then gives it a clear
    /// background, and the desktop shows through the title bar. The first
    /// frame, which is still hidden, restores the normal background; the
    /// shared GL configuration and the calculator's window are unaffected.
    fn make_ide_window_opaque(&mut self, ctx: &egui::Context) {
        if cfg!(target_os = "macos") && !self.ide_window_opaque {
            ctx.send_viewport_cmd(egui::ViewportCommand::Transparent(false));
        }
        self.ide_window_opaque = true;
    }

    fn update_frame(&mut self, ctx: &egui::Context) {
        let prev_calc_focus = self.state.calc_input_focus;

        // Scripted automation input (Xvfb tests) enters before any widget.

        // Completion and modal ownership are current before keys or pixels are handled.
        let selected_firmware_state = self.firmware_state.clone();
        if self.state.firmware_backend {
            self.state.vm_state = self.native_vm_state.clone();
        }
        self.poll_execution();
        self.native_vm_state = self.state.vm_state.clone();
        if self.state.firmware_backend {
            self.state.vm_state = selected_firmware_state;
        }
        self.poll_firmware();
        self.watch_engine_boot(ctx);
        self.refresh_native_catalog();
        self.state.input_owner = self.native_input_owner();
        // A calculator in its own window reads that window's keyboard.
        let windowed = self.calculator_windowed();
        if !windowed && !self.state.firmware_backend {
            self.route_native_keyboard(ctx);
        }
        self.poll_native_tools(ctx);

        // IDE shortcuts belong to the window that shows the IDE.
        if self.presentation == Presentation::Ide {
            self.menu_bar.handle_shortcuts(ctx, &mut self.state);
        }

        // Process any queued actions
        let actions = self.state.take_actions();
        for action in actions {
            self.handle_action(action, ctx);
        }
        self.state.input_owner = self.native_input_owner();

        // Live diagnostics (background, debounced) and the outline. Change
        // detection is by revision: no per-frame copy of the buffer.
        self.schedule_diagnostics(ctx);
        if let Some(tab) = self.editor.active_tab_mut() {
            let key = (tab.id, tab.revision());
            if self.outline_key != Some(key) {
                self.outline_key = Some(key);
                let doc = tab.document();
                let symbols = doc.analysis().symbols.clone();
                self.explorer.update_outline_from(&tab.content, &symbols);
            }
        }

        // Forward VM input while the calculator panel holds keyboard focus.
        if !windowed && self.state.firmware_backend {
            self.forward_calc_keys(ctx);
        }

        match self.presentation {
            Presentation::Ide => {
                self.make_ide_window_opaque(ctx);
                self.ide_panels(ctx);
                if self.calculator_windowed() {
                    self.show_calculator_viewport(ctx);
                } else {
                    self.calculator_lcd_frame(ctx);
                }
            }
            Presentation::Calculator => {
                self.calculator_window(ctx);
                if self.ide_window_open {
                    self.show_ide_viewport(ctx);
                }
            }
        }
        if let Some(text) = self.controller.shared.take_dialog_clipboard() {
            ctx.copy_text(text);
        }
        self.persist_native_ui();

        // Focus transition: clear held keys when focus is lost.
        if (self.last_calc_input_focus || prev_calc_focus) && !self.state.calc_input_focus {
            self.keypad.release(&mut self.state);
            self.controller.shared.clear_held_keys();
            self.controller.shared.set_touch(None);
            self.state.clear_held_keys();
            if let Some(f) = &self.firmware {
                f.send(ppl_engine::session::Command::ReleaseAll);
                if let Some(t) = self.last_touch.take() {
                    f.send(ppl_engine::session::Command::Touch {
                        status: 8,
                        x: t.x as u16,
                        y: t.y as u16,
                    });
                }
            }
            self.last_touch = None;
            self.deferred_touch_end = None;
            self.touch_start_time = None;
            self.touch_sample_time = None;
            self.pc_keys.clear();
        }
        self.last_calc_input_focus = self.state.calc_input_focus;

        // Poll the worker (terminal output, outcomes, debugger pauses).
        let selected_firmware_state = self.firmware_state.clone();
        if self.state.firmware_backend {
            self.state.vm_state = self.native_vm_state.clone();
        }
        self.poll_execution();
        self.native_vm_state = self.state.vm_state.clone();
        if self.state.firmware_backend {
            self.state.vm_state = selected_firmware_state;
        }
        self.poll_firmware();
        self.watch_engine_boot(ctx);
        self.poll_checked_source();
        self.poll_device(ctx);

        // Program manager and modal dialogs (also editor-aware: find/replace,
        // go-to-line) appear in the IDE's window; `ppl calc` without an open
        // IDE shows them over the calculator.
        if self.presentation == Presentation::Ide || !self.ide_window_open {
            self.ide_overlays(ctx);
        }
        if self.dialogs.close_all_confirmed && !self.close_confirmed {
            self.close_confirmed = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        // Workers wake the UI on output, display changes, completion and debug pauses.

        // Unsaved-changes guard on window close.
        if ctx.input(|i| i.viewport().close_requested()) {
            let unsaved = self.editor.tabs.iter().any(|t| t.modified);
            if unsaved && !self.close_confirmed {
                if !self.dialogs.show_confirm_close {
                    self.dialogs.show_confirm_close = true;
                    self.dialogs.confirm_close_all = true;
                }
                // The question is asked in the IDE, beside the unsaved tabs.
                self.ide_window_open = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
        }

        if !self.state.pending_actions.is_empty() {
            ctx.request_repaint();
        }
        // Scripted automation (Xvfb smoke tests).
        crate::ide::automation::maybe_pump(self, ctx);
    }
}

/// A dock tab header in the same style as the editor tab strip.
fn dock_tab_button(ui: &mut egui::Ui, title: &str, active: bool) -> bool {
    use crate::theme::{ACCENT_BLUE, TEXT_MUTED, TEXT_NORMAL};
    let font = egui::FontId::proportional(12.5);
    let w = ui.fonts(|f| {
        f.layout_no_wrap(title.to_string(), font.clone(), egui::Color32::WHITE)
            .size()
            .x
    });
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w + 24.0, 24.0), egui::Sense::click());
    let painter = ui.painter();
    if resp.hovered() && !active {
        painter.rect_filled(rect, 0.0, crate::theme::BG_WIDGET);
    }
    if active {
        painter.rect_filled(
            egui::Rect::from_min_size(
                egui::pos2(rect.min.x, rect.max.y - 2.0),
                egui::vec2(rect.width(), 2.0),
            ),
            0.0,
            ACCENT_BLUE,
        );
    }
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        title,
        font,
        if active { TEXT_NORMAL } else { TEXT_MUTED },
    );
    resp.clicked()
}

/// Launches the full native desktop IDE window.
/// How the desktop IDE starts.
#[derive(Debug, Clone, Default)]
pub struct LaunchOptions {
    pub file: Option<PathBuf>,
    /// Start on the authentic-firmware calculator instead of native, and
    /// send Run and Check there too (`ppl show`, `--firmware`).
    pub firmware: bool,
    /// The engine for this launch only; the saved choice is not changed.
    pub engine: Option<crate::ide::EngineChoice>,
    /// Check the opened file once at start (firmware Check when `firmware`).
    pub check: bool,
    /// `ppl calc`: the calculator alone, in its own borderless window.
    pub calculator: bool,
    /// Calculator window zoom in percent (otherwise the remembered zoom).
    pub zoom_percent: Option<u16>,
    /// Keep the calculator window above other windows.
    pub on_top: bool,
}

pub fn launch_ide(file: Option<PathBuf>) -> Result<(), Box<dyn std::error::Error>> {
    launch_ide_with(LaunchOptions {
        file,
        ..Default::default()
    })
}

/// `PPL_APP_STATE_DIR`: the directory for eframe's `app.ron` (window
/// geometry and egui memory), so automation and tests leave the user's own
/// state alone. Unset: eframe's default location.
fn app_state_file() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("PPL_APP_STATE_DIR").filter(|v| !v.is_empty())?);
    if let Err(error) = std::fs::create_dir_all(&dir) {
        tracing::warn!(dir = %dir.display(), "cannot create PPL_APP_STATE_DIR: {error}");
    }
    Some(dir.join("app.ron"))
}

pub fn launch_ide_with(options: LaunchOptions) -> Result<(), Box<dyn std::error::Error>> {
    let LaunchOptions {
        file,
        firmware,
        engine,
        check,
        calculator,
        zoom_percent,
        on_top,
    } = options;
    // An unusable script stops here, before any window opens.
    let automation = crate::ide::automation::Automation::from_env()?;
    let automation_failure = automation
        .as_ref()
        .map(crate::ide::automation::Automation::failure);
    let state_file = app_state_file();
    if automation.is_some() && state_file.is_none() {
        tracing::warn!(
            "automation is using your real window state (app.ron); set PPL_APP_STATE_DIR to a scratch directory"
        );
    }
    let screenshot_failure = automation
        .as_ref()
        .map(crate::ide::automation::Automation::screenshot_failure);
    let position = window_position_from_env();
    let (title, native_options) = if calculator {
        // Saved preferences decide the first size; the first frame fits it
        // to the monitor.
        let prefs = load_panel_preferences(None, default_layout_config_path().as_deref())
            .map(|p| p.calc_window)
            .unwrap_or_default();
        let zoom = zoom_percent.map_or(prefs.zoom, |p| f32::from(p) / 100.0);
        let mut viewport =
            crate::ide::calc_window::builder(on_top || prefs.on_top, zoom.clamp(0.35, 3.0));
        let position =
            position.or_else(|| crate::ide::calc_window::restore_position(prefs.position, None));
        if let Some(position) = position {
            viewport = viewport.with_position(position);
        }
        let options = eframe::NativeOptions {
            viewport,
            centered: position.is_none(),
            // Size follows the zoom preference, not eframe's window memory.
            persist_window: false,
            persistence_path: state_file.clone(),
            ..Default::default()
        };
        ("HP Prime Calculator", options)
    } else {
        let mut viewport = egui::ViewportBuilder::default()
            .with_inner_size([1440.0, 960.0])
            .with_min_inner_size([800.0, 500.0])
            .with_title("HP Prime PPL Emulator & Native IDE")
            // Lets a detached calculator window be transparent: windows
            // share one GL configuration. The IDE's panels stay opaque, and
            // on macOS `make_ide_window_opaque` does the same for its title bar.
            .with_transparent(true);
        if let Some(position) = position {
            viewport = viewport.with_position(position);
        }
        let options = eframe::NativeOptions {
            viewport,
            persistence_path: state_file.clone(),
            ..Default::default()
        };
        ("HP Prime PPL Emulator & Native IDE", options)
    };
    eframe::run_native(
        title,
        native_options,
        Box::new(move |cc| {
            let mut app = IdeDesktopApp::new(cc);
            crate::crash_context::register();
            if let Some(report) = ppl_diag::crash::take_unreported() {
                let notice = format!(
                    "An earlier session crashed; its report is {} (Help → Diagnostics lists crash reports)",
                    ppl_diag::paths::tilde(&report)
                );
                tracing::warn!("{notice}");
                app.console.print_diagnostic(&notice);
            }
            app.automation = automation;
            if calculator {
                app.presentation = Presentation::Calculator;
                // A position given in the environment is deliberate.
                app.calc_window_position_checked = position.is_some();
                if let Some(percent) = zoom_percent {
                    app.state.calc_window.zoom = f32::from(percent) / 100.0;
                }
                app.state.calc_window.on_top |= on_top;
            }
            if let Some(f) = file {
                app.open_file(f);
            }
            // The engine: the command line for this launch, else the saved
            // choice. Decided here, so building the app starts nothing.
            let choice = if firmware {
                app.run_target_override = Some(true);
                crate::ide::EngineChoice::Firmware
            } else {
                engine.unwrap_or(app.state.engine_choice)
            };
            let preflight = app.engine_preflight();
            app.start_engine(choice, preflight, &cc.egui_ctx);
            if check {
                app.state.queue_action(IdeAction::CheckSyntax);
            }
            Ok(Box::new(app))
        }),
    )?;
    if let Some(failure) = screenshot_failure.and_then(|failure| {
        failure
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
    }) {
        return Err(failure.into());
    }
    if let Some(failure) = automation_failure.and_then(|failure| {
        failure
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
    }) {
        return Err(failure.into());
    }
    Ok(())
}

/// `PPL_WINDOW_POS_X` / `PPL_WINDOW_POS_Y` place the main window (tests).
fn window_position_from_env() -> Option<egui::Pos2> {
    let x = std::env::var("PPL_WINDOW_POS_X")
        .ok()?
        .parse::<f32>()
        .ok()?;
    let y = std::env::var("PPL_WINDOW_POS_Y")
        .ok()?
        .parse::<f32>()
        .ok()?;
    Some(egui::pos2(x, y))
}

#[cfg(test)]
#[path = "app_compile_tests.rs"]
mod compile_tests;

#[cfg(test)]
#[path = "app_device_tests.rs"]
mod device_tests;

#[cfg(test)]
#[path = "app_calculator_tests.rs"]
mod calculator_tests;

#[cfg(test)]
#[path = "app_calc_window_tests.rs"]
mod calc_window_tests;

#[cfg(test)]
#[path = "app_clock_tests.rs"]
mod clock_tests;

#[cfg(test)]
#[path = "app_session_tests.rs"]
mod session_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn fresh_window_uses_current_numbers_and_saved_legacy_profile_restores_its_model() {
        let root = std::env::temp_dir().join(format!(
            "ppl-gui-model-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let legacy_path = root.join("legacy");
        let (profile, _) = crate::ide::native_profile::NativeProfile::open(&legacy_path).unwrap();
        let mut old = ppl_vm::SessionContext::default().memory_json();
        old["version"] = 4.into();
        old["settings"]
            .as_object_mut()
            .unwrap()
            .remove("numeric_version");
        profile.update("memory", old);
        profile.flush().unwrap();
        drop(profile);
        let legacy = IdeDesktopApp::for_window();
        assert_eq!(
            legacy
                .controller
                .session_snapshot()
                .settings
                .numeric_version,
            ppl_math::NumericVersion::Current15751
        );
        // The previous owner's writer releases its file lock asynchronously.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            match legacy.controller.open_native_profile(&legacy_path) {
                Ok(_) => break,
                Err(error)
                    if error == "Native profile is already open in another instance"
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(2))
                }
                Err(error) => panic!("{error}"),
            }
        }
        assert_eq!(
            legacy
                .controller
                .session_snapshot()
                .settings
                .numeric_version,
            ppl_math::NumericVersion::Legacy15157
        );
        let current = IdeDesktopApp::for_window();
        current
            .controller
            .open_native_profile(&root.join("new"))
            .unwrap();
        assert_eq!(
            current
                .controller
                .session_snapshot()
                .settings
                .numeric_version,
            ppl_math::NumericVersion::Current15751
        );
        drop(current);
        drop(legacy);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn test_ide_desktop_app_defaults() {
        let app = IdeDesktopApp::default();
        assert!(app.state.show_explorer);
        assert!(app.state.show_calculator);
        assert!(app.state.show_bottom_dock);
        assert!(app.state.show_status_bar);
        assert_eq!(app.state.active_dock_tab, DockTab::Output);
        assert_eq!(app.state.vm_state, crate::ide::VmExecutionState::Idle);
        assert_eq!(app.editor.tabs.len(), 1);
        assert_eq!(app.editor.tabs[0].title, "DEMO.ppl");
    }

    #[test]
    fn the_ide_window_starts_without_an_open_program() {
        let ctx = egui::Context::default();
        let mut app = IdeDesktopApp::for_window();
        assert!(app.editor.tabs.is_empty());
        assert!(app.editor.active_tab().is_none());
        // Run and Check with nothing open do nothing rather than fail.
        app.handle_action(IdeAction::RunProgram, &ctx);
        app.handle_action(IdeAction::CheckSyntax, &ctx);
        assert!(app.editor.tabs.is_empty());
        // A program opened from the command line is the only tab.
        let dir = std::env::temp_dir().join(format!("ide-start-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("MINE.ppl");
        std::fs::write(&file, "EXPORT MINE()\nBEGIN\n RETURN 1;\nEND;\n").unwrap();
        app.open_file(file);
        assert_eq!(app.editor.tabs.len(), 1);
        assert_eq!(app.editor.tabs[0].title, "MINE.ppl");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_ide_desktop_app_panel_toggles() {
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();

        app.handle_action(IdeAction::ToggleExplorer, &ctx);
        assert!(!app.state.show_explorer);

        app.handle_action(IdeAction::ToggleCalculator, &ctx);
        assert!(!app.state.show_calculator);

        app.handle_action(IdeAction::ToggleBottomDock, &ctx);
        assert!(!app.state.show_bottom_dock);

        app.handle_action(IdeAction::ToggleStatusBar, &ctx);
        assert!(!app.state.show_status_bar);

        // Toggle back
        app.handle_action(IdeAction::ToggleExplorer, &ctx);
        assert!(app.state.show_explorer);
    }

    #[test]
    fn test_ide_desktop_app_layout_reset() {
        let mut app = IdeDesktopApp::default();
        app.state.show_explorer = false;
        app.state.show_calculator = false;
        app.state.explorer_width = 100.0;

        app.state.reset_layout();
        assert!(app.state.show_explorer);
        assert!(app.state.show_calculator);
        assert_eq!(app.state.explorer_width, 220.0);
    }

    #[test]
    fn test_ide_desktop_app_tab_lifecycle_and_breakpoints() {
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();

        app.handle_action(IdeAction::NewProgram, &ctx);
        assert_eq!(app.editor.tabs.len(), 2);
        assert_eq!(app.editor.active_tab_index, 1);

        // Toggle breakpoint
        app.handle_action(IdeAction::ToggleBreakpoint(4), &ctx);
        assert!(app.editor.active_tab().unwrap().breakpoints.contains(&4));
        app.handle_action(IdeAction::ToggleBreakpoint(4), &ctx);
        assert!(!app.editor.active_tab().unwrap().breakpoints.contains(&4));

        // Close tab
        app.handle_action(IdeAction::CloseActiveTab, &ctx);
        assert_eq!(app.editor.tabs.len(), 1);
        assert_eq!(app.editor.active_tab_index, 0);
    }

    #[test]
    fn test_ide_desktop_app_syntax_check_diagnostics() {
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();

        // Valid program
        app.handle_action(IdeAction::CheckSyntax, &ctx);
        for _ in 0..1000 {
            app.poll_native_compile();
            if app.native_compile.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(app.problems.items.len(), 0);

        // Invalid program
        app.editor.active_tab_mut().unwrap().content =
            "EXPORT ERR() BEGIN LOCAL x := ; END;".to_string();
        app.handle_action(IdeAction::CheckSyntax, &ctx);
        for _ in 0..1000 {
            app.poll_native_compile();
            if app.native_compile.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!app.problems.items.is_empty());
        assert_eq!(app.state.active_dock_tab, DockTab::Problems);
        assert!(app.state.show_bottom_dock);
    }

    #[test]
    fn test_ide_desktop_app_vm_state_flow() {
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();

        app.handle_action(IdeAction::RunProgram, &ctx);
        assert_eq!(app.state.vm_state, crate::ide::VmExecutionState::Running);

        app.handle_action(IdeAction::StopProgram, &ctx);
        assert_eq!(app.state.vm_state, crate::ide::VmExecutionState::Idle);
        assert!(
            app.controller
                .is_interrupted
                .load(std::sync::atomic::Ordering::SeqCst)
        );
    }

    #[test]
    fn test_persistent_panel_state_roundtrip() {
        let state = IdeAppState {
            show_explorer: false,
            show_calculator: true,
            show_bottom_dock: false,
            show_status_bar: false,
            explorer_width: 300.0,
            calculator_width: 400.0,
            bottom_height: 220.0,
            active_dock_tab: DockTab::Variables,
            ..Default::default()
        };

        let persistent = state.to_persistent();
        let json = serde_json::to_string(&persistent).expect("serialize");
        let restored: crate::ide::PersistentPanelState =
            serde_json::from_str(&json).expect("deserialize");

        let mut new_state = IdeAppState::default();
        new_state.apply_persistent(&restored);

        assert!(!new_state.show_explorer);
        assert!(new_state.show_calculator);
        assert!(!new_state.show_bottom_dock);
        assert!(!new_state.show_status_bar);
        assert_eq!(new_state.explorer_width, 300.0);
        assert_eq!(new_state.calculator_width, 400.0);
        assert_eq!(new_state.bottom_height, 220.0);
        assert_eq!(new_state.active_dock_tab, DockTab::Variables);
    }

    #[test]
    fn test_new_program_dialog_name_respected() {
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();
        app.dialogs.new_prog_name = "FACTORIAL".to_string();
        app.handle_action(IdeAction::NewProgram, &ctx);
        let tab = app.editor.active_tab().unwrap();
        assert_eq!(tab.title, "FACTORIAL.ppl");
        assert!(tab.content.contains("EXPORT FACTORIAL()"));
    }

    #[test]
    fn test_ide_desktop_app_unsaved_buffer_run() {
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();

        let tab = app.editor.active_tab_mut().unwrap();
        tab.path = None; // Unsaved
        tab.modified = true;
        tab.content = "EXPORT FOO() BEGIN PRINT(100+23); RETURN 123; END;".to_string();

        app.handle_action(IdeAction::RunProgram, &ctx);
        assert_eq!(app.state.vm_state, crate::ide::VmExecutionState::Running);

        for _ in 0..200 {
            app.poll_execution();
            if matches!(app.state.vm_state, crate::ide::VmExecutionState::Terminated) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        assert_eq!(app.state.vm_state, crate::ide::VmExecutionState::Terminated);
        assert!(app.console.plain_text().contains("123"));
    }

    #[test]
    fn test_valid_ppl_with_unemulated_commands_is_not_an_error() {
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();
        app.editor.active_tab_mut().unwrap().content = "EXPORT ASK()\nBEGIN\n  LOCAL r;\n  INPUT(r,\"T\",\"r=\",\"help\",1,5);\n  IF r > 99 THEN RETURN SOLVE(X^2-1, X, 2); END;\n  RETURN append({1}, r);\nEND;\n".to_string();
        app.handle_action(IdeAction::CheckSyntax, &ctx);
        for _ in 0..1000 {
            app.poll_native_compile();
            if app.native_compile.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let classes: Vec<_> = app.problems.items.iter().map(|p| p.class).collect();
        assert!(!classes.is_empty());
        assert!(
            classes
                .iter()
                .all(|c| *c == ppl_syntax::DiagnosticClass::Compatibility),
            "only compatibility diagnostics: {:#?}",
            app.problems.items
        );
        assert_eq!(app.problems.error_count(), 0);
        let tab_id = app.editor.active_tab().unwrap().id;
        assert!(app.problems.items.iter().all(|p| p.tab == Some(tab_id)));
        assert!(app.problems.items.iter().all(|p| p.file == "DEMO.ppl"));
    }

    #[test]
    fn test_runtime_error_is_reported_as_runtime_problem() {
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();
        app.editor.active_tab_mut().unwrap().content =
            "EXPORT EV()\nBEGIN\n  PRINT(1);\n  RETURN AFilesB(\"x\");\nEND;\n".to_string();
        app.handle_action(IdeAction::RunProgram, &ctx);
        for _ in 0..300 {
            app.poll_execution();
            if matches!(app.state.vm_state, crate::ide::VmExecutionState::Error(_)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let runtime: Vec<_> = app
            .problems
            .items
            .iter()
            .filter(|p| p.class == ppl_syntax::DiagnosticClass::Runtime)
            .collect();
        assert_eq!(runtime.len(), 1, "{:#?}", app.problems.items);
        assert_eq!(runtime[0].line, 4);
        assert!(
            runtime[0].message.contains("AFilesB"),
            "{}",
            runtime[0].message
        );
        // The compatibility warning about AFilesB is a separate entry.
        assert!(
            app.problems
                .items
                .iter()
                .any(|p| p.class == ppl_syntax::DiagnosticClass::Compatibility
                    && p.code == "unsupported-command")
        );
    }

    #[test]
    fn test_problem_navigation_switches_to_the_right_tab() {
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();
        let first = app.editor.active_tab().unwrap().id;
        app.editor.new_tab("OTHER.ppl", "EXPORT O()\nBEGIN\nEND;\n");
        assert_eq!(app.editor.active_tab_index, 1);
        app.handle_action(
            IdeAction::NavigateToLocation {
                tab: Some(first),
                line: 3,
                col: 3,
            },
            &ctx,
        );
        assert_eq!(app.editor.active_tab_index, 0);
        let tab = app.editor.active_tab().unwrap();
        // Line 3 of DEMO.ppl starts at char 20; col 3 is char 22.
        assert_eq!(tab.pending_jump, Some(22));
    }

    #[test]
    fn test_live_diagnostics_run_in_background_and_follow_edits() {
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();
        let frame = |app: &mut IdeDesktopApp| {
            let _ = ctx.run(Default::default(), |ctx| app.schedule_diagnostics(ctx));
        };
        app.editor.active_tab_mut().unwrap().content =
            "EXPORT PROG()\nBEGIN\n  RETURN undeclared;\nEND;\n".to_string();
        let mut found = false;
        for _ in 0..400 {
            frame(&mut app);
            if app.problems.error_count() > 0 {
                found = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(found, "first check of a tab runs without waiting");
        assert_eq!(app.problems.items[0].code, "undeclared-identifier");

        // Fix the error: results for the old revision are discarded and the
        // new revision is checked after the quiet period.
        app.editor.active_tab_mut().unwrap().content =
            "EXPORT PROG()\nBEGIN\n  RETURN 1;\nEND;\n".to_string();
        let mut cleared = false;
        for _ in 0..400 {
            frame(&mut app);
            if app.problems.items.is_empty() {
                cleared = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(cleared, "{:#?}", app.problems.items);
    }

    #[test]
    fn test_problems_cover_inactive_tabs() {
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();
        app.editor.new_tab(
            "BROKEN.ppl",
            "EXPORT BROKEN()\nBEGIN\n  PRINT(\"open);\nEND;\n",
        );
        app.editor.new_tab("OK.ppl", "EXPORT OKAY()\nBEGIN\nEND;\n");
        // The broken tab is never activated.
        let mut seen = false;
        for _ in 0..400 {
            let _ = ctx.run(Default::default(), |ctx| app.schedule_diagnostics(ctx));
            if app.problems.items.iter().any(|p| p.file == "BROKEN.ppl") {
                seen = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(seen, "{:#?}", app.problems.items);
        let item = app
            .problems
            .items
            .iter()
            .find(|p| p.code == "unclosed-string")
            .unwrap();
        assert_eq!(
            (item.line, item.class),
            (5, ppl_syntax::DiagnosticClass::Syntax)
        );
    }

    #[test]
    fn test_ide_desktop_app_restart_program() {
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();

        let tab = app.editor.active_tab_mut().unwrap();
        tab.content = "EXPORT TEST() BEGIN RETURN 42; END;".to_string();

        app.handle_action(IdeAction::RunProgram, &ctx);
        app.handle_action(IdeAction::StopProgram, &ctx);
        assert_eq!(app.state.vm_state, crate::ide::VmExecutionState::Idle);

        // Restart must clear interrupt and successfully run
        app.handle_action(IdeAction::RestartProgram, &ctx);
        assert_eq!(app.state.vm_state, crate::ide::VmExecutionState::Running);

        for _ in 0..200 {
            app.poll_execution();
            if matches!(app.state.vm_state, crate::ide::VmExecutionState::Terminated) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        assert_eq!(app.state.vm_state, crate::ide::VmExecutionState::Terminated);
    }

    #[test]
    fn test_ide_desktop_app_f5_continues_when_paused() {
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();

        app.state.vm_state = crate::ide::VmExecutionState::Paused;
        // In paused state, RunProgram (dispatched by F5) should route to ContinueExecution
        app.handle_action(IdeAction::RunProgram, &ctx);
        // If controller wasn't actually paused, status message is set to "Not paused"
        // confirming that ContinueExecution was dispatched rather than RunProgram failing with "Already running".
        assert_eq!(app.state.status_message, "Not paused");
    }

    #[test]
    fn test_run_config_dialog_lists_exported_functions() {
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();

        let tab = app.editor.active_tab_mut().unwrap();
        tab.content = "EXPORT SQUARE(x)\nBEGIN\n  RETURN x*x;\nEND;\nEXPORT MAIN()\nBEGIN\n  RETURN SQUARE(3);\nEND;"
            .to_string();

        app.handle_action(IdeAction::ShowRunConfigDialog, &ctx);
        assert!(app.dialogs.show_run_config);
        assert_eq!(
            app.dialogs.run_config_entries,
            vec![("SQUARE".to_string(), 1), ("MAIN".to_string(), 0),]
        );
    }

    #[test]
    fn test_run_config_executes_parameterized_function() {
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();

        let tab = app.editor.active_tab_mut().unwrap();
        tab.content = "EXPORT SQUARE(x)\nBEGIN\n  RETURN x*x;\nEND;".to_string();
        // Simulate the dialog's Save & Run: configured entry + arguments.
        tab.run_entry = Some("SQUARE".to_string());
        tab.run_args = "5".to_string();

        app.handle_action(IdeAction::RunProgram, &ctx);
        assert_eq!(app.state.vm_state, crate::ide::VmExecutionState::Running);

        for _ in 0..200 {
            app.poll_execution();
            if matches!(app.state.vm_state, crate::ide::VmExecutionState::Terminated) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        assert_eq!(app.state.vm_state, crate::ide::VmExecutionState::Terminated);
        assert!(app.console.plain_text().contains("returned 25"));
    }

    #[test]
    fn test_run_config_reports_bad_argument_errors() {
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();

        let tab = app.editor.active_tab_mut().unwrap();
        tab.content = "EXPORT SQUARE(x)\nBEGIN\n  RETURN x*x;\nEND;".to_string();
        tab.run_entry = Some("SQUARE".to_string());
        tab.run_args = "{unclosed".to_string();

        app.handle_action(IdeAction::RunProgram, &ctx);
        for _ in 0..200 {
            app.poll_execution();
            if matches!(
                app.state.vm_state,
                crate::ide::VmExecutionState::Error(_) | crate::ide::VmExecutionState::Terminated
            ) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(matches!(
            app.state.vm_state,
            crate::ide::VmExecutionState::Error(_)
        ));
        assert!(app.console.plain_text().contains("bad argument"));
    }

    #[test]
    fn test_run_config_switches_between_exported_functions() {
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();

        let tab = app.editor.active_tab_mut().unwrap();
        tab.content = "EXPORT ADD(a, b)\nBEGIN\n  RETURN a+b;\nEND;\nEXPORT DOUBLE(a)\nBEGIN\n  RETURN 2*a;\nEND;"
            .to_string();

        // First run: ADD(2,3) -> 5.
        tab.run_entry = Some("ADD".to_string());
        tab.run_args = "2, 3".to_string();
        app.handle_action(IdeAction::RunProgram, &ctx);
        for _ in 0..200 {
            app.poll_execution();
            if app.controller.outcome().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = app.controller.join_current();
        assert!(app.console.plain_text().contains("returned 5"));

        // Second run: DOUBLE(21) -> 42.
        let tab = app.editor.active_tab_mut().unwrap();
        tab.run_entry = Some("DOUBLE".to_string());
        tab.run_args = "21".to_string();
        app.state.vm_state = crate::ide::VmExecutionState::Idle;
        app.handle_action(IdeAction::RunProgram, &ctx);
        for _ in 0..200 {
            app.poll_execution();
            if app.controller.outcome().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = app.controller.join_current();
        assert!(app.console.plain_text().contains("returned 42"));
    }

    #[test]
    fn test_dual_backend_state_preservation() {
        let ctx = egui::Context::default();
        // This test checks UI state routing, not proprietary-image startup.
        // A real missing-resource error must not race the simulated status.
        let mut app = IdeDesktopApp {
            firmware: Some(crate::ide::firmware::FirmwareClient::with_test_frame(
                crate::ide::firmware::Frame {
                    generation: 1,
                    micros: 0,
                    pixels: vec![0xff00_0000; 320 * 240].into(),
                },
            )),
            ..Default::default()
        };
        app.editor.active_tab_mut().unwrap().content =
            "EXPORT TEST()\nBEGIN\n PRINT(\"Dual-backend\");\nEND;\n".into();
        app.editor.active_tab_mut().unwrap().breakpoints.insert(3);
        app.console.print_diagnostic("Pre-switch log");

        // Verify initial Native PPL state
        assert!(!app.state.firmware_backend);
        app.state.vm_state = crate::ide::VmExecutionState::Paused;

        // Never start the developer's configured firmware (or create a
        // calculator profile in their data folder) from a unit test.
        app.state.firmware.firmware = "/nonexistent/ppl-test/armfir.elf".into();
        // Switch to G1 Firmware
        app.handle_action(IdeAction::SelectBackend(true), &ctx);
        assert!(app.state.firmware_backend);
        assert_eq!(app.state.vm_state, crate::ide::VmExecutionState::Idle);
        // Breakpoints, console, and display reset sentinel are preserved
        assert!(app.editor.active_tab().unwrap().breakpoints.contains(&3));
        assert!(app.console.plain_text().contains("Pre-switch log"));
        assert_eq!(app.display.last_generation, u64::MAX);

        // Simulate firmware execution state change
        app.firmware_state = crate::ide::VmExecutionState::Running;
        app.poll_firmware();
        assert_eq!(app.state.vm_state, crate::ide::VmExecutionState::Running);

        // Switch back to Native PPL
        app.handle_action(IdeAction::SelectBackend(false), &ctx);
        assert!(!app.state.firmware_backend);
        // Native state restored to Paused!
        assert_eq!(app.state.vm_state, crate::ide::VmExecutionState::Paused);
        assert!(app.editor.active_tab().unwrap().breakpoints.contains(&3));
        assert!(app.console.plain_text().contains("Pre-switch log"));
        assert_eq!(app.display.last_generation, u64::MAX);
    }
}

#[cfg(test)]
mod layout_and_persistence_tests {
    use super::*;
    use crate::ide::layout::WorkspaceLayout;

    #[test]
    fn test_native_layout_transitions_use_explicit_return_to_editor() {
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();

        assert_eq!(app.state.layout, WorkspaceLayout::Split);
        assert_eq!(app.state.previous_layout, WorkspaceLayout::Split);

        // 1. Transition Split -> Calculator
        app.handle_action(IdeAction::SetLayout(WorkspaceLayout::Calculator), &ctx);
        assert_eq!(app.state.layout, WorkspaceLayout::Calculator);
        assert_eq!(app.state.previous_layout, WorkspaceLayout::Split);

        // 2. Native Esc belongs to calculator navigation. The explicit
        // Return to editor control restores Split independently.
        app.state.calc_input_focus = false;
        let mut raw = egui::RawInput::default();
        raw.events.push(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = ctx.run(raw, |_| {});
        app.menu_bar.handle_shortcuts(&ctx, &mut app.state);
        let actions = app.state.take_actions();
        assert!(actions.is_empty());
        app.handle_action(IdeAction::SetLayout(WorkspaceLayout::Split), &ctx);
        assert_eq!(app.state.layout, WorkspaceLayout::Split);

        // 3. Transition Editor Focus -> Calculator
        app.handle_action(IdeAction::SetLayout(WorkspaceLayout::Editor), &ctx);
        assert_eq!(app.state.layout, WorkspaceLayout::Editor);
        assert_eq!(app.state.previous_layout, WorkspaceLayout::Split);

        app.handle_action(IdeAction::SetLayout(WorkspaceLayout::Calculator), &ctx);
        assert_eq!(app.state.layout, WorkspaceLayout::Calculator);
        assert_eq!(app.state.previous_layout, WorkspaceLayout::Editor);

        // 4. Repeated Calculator calls never overwrite previous_layout
        app.handle_action(IdeAction::SetLayout(WorkspaceLayout::Calculator), &ctx);
        assert_eq!(app.state.previous_layout, WorkspaceLayout::Editor);

        // 5. Return to editor restores the previous Editor layout.
        let mut raw = egui::RawInput::default();
        raw.events.push(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = ctx.run(raw, |_| {});
        app.menu_bar.handle_shortcuts(&ctx, &mut app.state);
        let actions = app.state.take_actions();
        assert!(actions.is_empty());
        app.handle_action(IdeAction::SetLayout(WorkspaceLayout::Editor), &ctx);
        assert_eq!(app.state.layout, WorkspaceLayout::Editor);
    }

    #[test]
    fn test_escape_does_not_restore_layout_when_calc_focused() {
        let mut app = IdeDesktopApp::default();
        let ctx = egui::Context::default();

        app.handle_action(IdeAction::SetLayout(WorkspaceLayout::Calculator), &ctx);
        app.state.calc_input_focus = true;

        let mut raw = egui::RawInput::default();
        raw.events.push(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = ctx.run(raw, |_| {});
        app.menu_bar.handle_shortcuts(&ctx, &mut app.state);
        let actions = app.state.take_actions();
        assert!(
            actions.is_empty(),
            "Escape must be consumed by calculator, not restore layout"
        );
    }

    #[test]
    fn test_clamping_isolation_and_persistence() {
        let state = IdeAppState {
            calculator_width: 450.0,
            explorer_width: 250.0,
            ..Default::default()
        };

        // Narrow width clamping limits
        let limits = crate::ide::layout::PanelLimits::for_width(700.0, true);
        assert!(limits.calculator_max < 450.0);

        // Persistent serialization must retain the original preferred values
        let p = state.to_persistent();
        assert_eq!(p.calculator_width, 450.0);
        assert_eq!(p.explorer_width, 250.0);
    }

    #[test]
    fn test_sanitization_of_corrupt_previous_layout() {
        let mut state = IdeAppState::default();
        let mut p = state.to_persistent();
        p.previous_layout = WorkspaceLayout::Calculator;
        state.apply_persistent(&p);
        assert_eq!(state.previous_layout, WorkspaceLayout::Split);
    }
}

#[cfg(test)]
mod versioned_preferences_tests {
    use super::*;

    #[derive(Default)]
    struct Storage(HashMap<String, String>);
    impl eframe::Storage for Storage {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }
        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.into(), value);
        }
        fn flush(&mut self) {}
    }

    #[test]
    fn legacy_import_does_not_override_versioned_file_after_old_app_autosaves() {
        let dir = std::env::temp_dir().join(format!("ppl-versioned-prefs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("layout-v2.json");
        let _ = std::fs::remove_file(&path);
        let legacy = dir.join("layout.json");
        let mut storage = Storage::default();
        let old = crate::ide::PersistentPanelState {
            firmware_backend: true,
            ..Default::default()
        };
        let old_json = serde_json::to_string(&old).unwrap();
        storage.0.insert("ide_panel_state".into(), old_json.clone());
        std::fs::write(&legacy, &old_json).unwrap();
        assert_eq!(
            load_panel_preferences(Some(&storage), Some(&path)),
            Some(old)
        );
        let current = crate::ide::PersistentPanelState {
            show_compare: true,
            firmware_backend: false,
            ..Default::default()
        };
        std::fs::write(&path, serde_json::to_string(&current).unwrap()).unwrap();
        // Simulate an old process replacing both legacy stores after our save.
        std::fs::write(&legacy, &old_json).unwrap();
        storage.0.clear();
        storage.0.insert("ide_panel_state".into(), old_json.clone());
        assert_eq!(
            load_panel_preferences(Some(&storage), Some(&path)),
            Some(current)
        );
        assert_eq!(std::fs::read_to_string(&legacy).unwrap(), old_json);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn versioned_storage_key_precedes_legacy_storage_when_file_is_unavailable() {
        let mut storage = Storage::default();
        storage.0.insert("ide_panel_state".into(), "{}".into());
        let current = crate::ide::PersistentPanelState {
            show_compare: true,
            ..Default::default()
        };
        storage.0.insert(
            PANEL_STATE_KEY.into(),
            serde_json::to_string(&current).unwrap(),
        );
        assert_eq!(load_panel_preferences(Some(&storage), None), Some(current));
    }
}

#[cfg(test)]
#[path = "app_catalog_tests.rs"]
mod catalog_tests;

#[cfg(test)]
#[path = "app_plot_tests.rs"]
mod plot_view_tests;

#[cfg(all(test, feature = "giac-integration"))]
#[path = "app_cas_catalog_tests.rs"]
mod cas_catalog_tests;
