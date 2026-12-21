//! Help → Diagnostics: the build, where logs, crash reports and state are
//! kept, the engine and firmware session, recent log lines and the Native
//! trace, and *Copy debug info* (the same Markdown as
//! `ppl doctor --bug-report`, plus the IDE's engine state).
use egui::{RichText, ScrollArea, Window};
use std::path::PathBuf;
use std::sync::mpsc;

/// The window's state; the app gathers [`DebugInfo`] each frame it is open.
#[derive(Default)]
pub struct DiagnosticsWindow {
    pub open: bool,
    copying: Option<mpsc::Receiver<String>>,
    copied: Option<std::time::Instant>,
}

impl std::fmt::Debug for DiagnosticsWindow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DiagnosticsWindow")
            .field("open", &self.open)
            .finish_non_exhaustive()
    }
}

/// What the window shows, gathered by the app.
pub struct DebugInfo {
    /// Labelled paths; each gets an *Open folder* button.
    pub paths: Vec<(&'static str, Option<PathBuf>)>,
    /// Labelled one-line facts (engine, session, …).
    pub facts: Vec<(&'static str, String)>,
    /// The firmware session's last failure, whole (it can span lines).
    pub firmware_error: Option<String>,
    pub native_trace: Vec<String>,
    /// Firmware settings for the bug report's setup checks.
    pub firmware_overrides: ppl_engine::firmware_options::AssetPaths,
}

impl DiagnosticsWindow {
    pub fn show(&mut self, ctx: &egui::Context, info: DebugInfo) {
        if !self.open {
            return;
        }
        if let Some(text) = self.copying.as_ref().and_then(|rx| rx.try_recv().ok()) {
            ctx.copy_text(text);
            self.copying = None;
            self.copied = Some(std::time::Instant::now());
        }
        let mut open = self.open;
        Window::new("Diagnostics")
            .open(&mut open)
            .default_width(640.0)
            .default_height(520.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.label(RichText::new(ppl_diag::build::describe_current()).strong());
                ui.horizontal(|ui| {
                    let busy = self.copying.is_some();
                    if ui
                        .add_enabled(!busy, egui::Button::new("Copy debug info"))
                        .on_hover_text("Markdown for a bug report: build, platform, setup checks and engine state (home shown as ~)")
                        .clicked()
                    {
                        self.start_copy(ctx, &info);
                    }
                    if busy {
                        ui.spinner();
                    } else if self
                        .copied
                        .is_some_and(|at| at.elapsed().as_secs() < 3)
                    {
                        ui.label("Copied");
                    }
                });
                ui.separator();
                ScrollArea::vertical().show(ui, |ui| {
                    egui::Grid::new("diagnostics-facts")
                        .num_columns(2)
                        .striped(true)
                        .show(ui, |ui| {
                            for (name, value) in &info.facts {
                                ui.label(*name);
                                ui.label(value);
                                ui.end_row();
                            }
                            for (name, value) in ppl_diag::report::diagnostics_lines() {
                                ui.label(name);
                                ui.label(value);
                                ui.end_row();
                            }
                        });
                    ui.add_space(6.0);
                    ui.heading("Files");
                    egui::Grid::new("diagnostics-paths")
                        .num_columns(3)
                        .show(ui, |ui| {
                            for (name, path) in &info.paths {
                                ui.label(*name);
                                match path {
                                    Some(path) => {
                                        ui.label(ppl_diag::paths::tilde(path));
                                        let folder = if path.is_dir() {
                                            Some(path.clone())
                                        } else {
                                            path.parent().map(PathBuf::from)
                                        };
                                        let exists = folder.as_ref().is_some_and(|f| f.is_dir());
                                        if ui
                                            .add_enabled(exists, egui::Button::new("Open folder"))
                                            .clicked()
                                        {
                                            if let Some(folder) = folder {
                                                open_folder(&folder);
                                            }
                                        }
                                    }
                                    None => {
                                        ui.label("—");
                                        ui.label("");
                                    }
                                }
                                ui.end_row();
                            }
                        });
                    if let Some(error) = &info.firmware_error {
                        ui.add_space(6.0);
                        ui.heading("Last firmware session error");
                        ui.add(
                            egui::TextEdit::multiline(&mut error.as_str())
                                .code_editor()
                                .desired_rows(4),
                        );
                    }
                    ui.add_space(6.0);
                    ui.heading("Recent log");
                    let mut log = ppl_diag::ring::recent(200).join("\n");
                    if log.is_empty() {
                        log = "(nothing logged yet; PPL_LOG=debug logs more)".into();
                    }
                    ui.add(
                        egui::TextEdit::multiline(&mut log.as_str())
                            .code_editor()
                            .desired_rows(10),
                    );
                    if !info.native_trace.is_empty() {
                        ui.add_space(6.0);
                        ui.heading("Native trace (newest last)");
                        let mut trace = info.native_trace.join("\n");
                        ui.add(
                            egui::TextEdit::multiline(&mut trace)
                                .code_editor()
                                .desired_rows(8),
                        );
                    }
                });
            });
        self.open = open;
    }

    /// Builds the Markdown off the UI thread: the setup checks ask the
    /// firmware helper which protocol and commit it speaks.
    fn start_copy(&mut self, ctx: &egui::Context, info: &DebugInfo) {
        let (tx, rx) = mpsc::channel();
        let overrides = info.firmware_overrides.clone();
        let mut extra: Vec<(String, String)> = info
            .facts
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect();
        if let Some(error) = &info.firmware_error {
            extra.push((
                "last firmware error".into(),
                error.lines().next().unwrap_or_default().to_owned(),
            ));
        }
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let report =
                ppl_engine::preflight::inspect_with_helper(ppl_engine::Engine::Firmware, overrides);
            let _ = tx.send(ppl_engine::preflight::bug_report_markdown(&report, &extra));
            ctx.request_repaint();
        });
        self.copying = Some(rx);
    }
}

/// Opens `folder` in the platform's file manager.
fn open_folder(folder: &std::path::Path) {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    if let Err(error) = std::process::Command::new(program).arg(folder).spawn() {
        tracing::warn!(folder = %folder.display(), "cannot open the folder: {error}");
    }
}
