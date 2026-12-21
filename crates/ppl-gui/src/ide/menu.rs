//! Main menu bar component and global keyboard shortcut handling.

use super::{DockTab, IdeAction, IdeAppState, IdePanel, VmExecutionState};
use egui::Key;

/// Top menu bar for the IDE desktop shell.
#[derive(Debug, Default)]
pub struct MenuBar;

impl MenuBar {
    pub fn new() -> Self {
        Self
    }

    /// Checks global keyboard shortcuts and queues corresponding actions.
    pub fn handle_shortcuts(&self, ctx: &egui::Context, state: &mut IdeAppState) {
        if state.input_owner == super::native::InputOwner::IdeModal {
            return;
        }
        // The firmware calculator owns the keyboard while focused (F1–F12
        // are calculator keys): only Stop stays an IDE shortcut. Clicking the
        // editor returns the keyboard to the IDE.
        if state.firmware_backend && state.calc_input_focus {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, Key::F5)) {
                state.queue_action(IdeAction::StopProgram);
            }
            return;
        }
        // Consumed, so the editor never sees it; matched on the event's own
        // modifiers.
        let send = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
        if ctx.input_mut(|i| i.consume_key(send, Key::U)) {
            state.queue_action(IdeAction::SendToCalculator);
        }
        // Stop remains available while a program/dialog owns calculator focus.
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, Key::F5)) {
            state.queue_action(IdeAction::StopProgram);
            return;
        }
        if !state.firmware_backend
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::F5))
        {
            state.queue_action(if state.vm_state == VmExecutionState::Paused {
                IdeAction::ContinueExecution
            } else {
                IdeAction::RunProgram
            });
            return;
        }
        ctx.input(|i| {
            // Hotkeys with Ctrl / Command
            if i.modifiers.command {
                if i.key_pressed(Key::N) {
                    state.queue_action(IdeAction::ShowNewProgramDialog);
                } else if i.key_pressed(Key::O) {
                    state.queue_action(IdeAction::OpenFile(None));
                } else if i.key_pressed(Key::S) {
                    if i.modifiers.shift {
                        state.queue_action(IdeAction::SaveActiveFileAs);
                    } else {
                        state.queue_action(IdeAction::SaveActiveFile);
                    }
                } else if i.key_pressed(Key::W) {
                    state.queue_action(IdeAction::CloseActiveTab);
                } else if i.key_pressed(Key::B) {
                    state.queue_action(IdeAction::ToggleExplorer);
                } else if i.key_pressed(Key::K) {
                    state.queue_action(IdeAction::ToggleCalculator);
                } else if i.key_pressed(Key::J) {
                    state.queue_action(IdeAction::ToggleBottomDock);
                } else if i.key_pressed(Key::F) {
                    state.queue_action(IdeAction::ShowFind);
                } else if i.key_pressed(Key::H) {
                    state.queue_action(IdeAction::ShowFindReplaceDialog);
                } else if i.key_pressed(Key::G) {
                    state.queue_action(IdeAction::ShowGoToLineDialog);
                } else if i.key_pressed(Key::Equals) || i.key_pressed(Key::Plus) {
                    state.queue_action(IdeAction::ZoomEditorFont(1));
                } else if i.key_pressed(Key::Minus) {
                    state.queue_action(IdeAction::ZoomEditorFont(-1));
                } else if i.key_pressed(Key::Num0) {
                    state.queue_action(IdeAction::ZoomEditorFont(0));
                }
            }

            if state.calc_input_focus {
                return;
            }

            // Restore previous layout when Escape is pressed in Expanded Calculator mode
            // without calculator input focus.
            if state.firmware_backend
                && state.layout == super::layout::WorkspaceLayout::Calculator
                && i.key_pressed(Key::Escape)
            {
                let target = if state.previous_layout != super::layout::WorkspaceLayout::Calculator
                {
                    state.previous_layout
                } else {
                    super::layout::WorkspaceLayout::Split
                };
                state.queue_action(IdeAction::SetLayout(target));
                return;
            }

            // Function keys
            if i.key_pressed(Key::F5) {
                if i.modifiers.shift {
                    state.queue_action(IdeAction::StopProgram);
                } else if i.modifiers.command {
                    state.queue_action(IdeAction::RestartProgram);
                } else if state.vm_state == VmExecutionState::Paused {
                    state.queue_action(IdeAction::ContinueExecution);
                } else {
                    state.queue_action(IdeAction::RunProgram);
                }
            } else if i.key_pressed(Key::F7) {
                state.queue_action(IdeAction::CheckSyntax);
            } else if i.key_pressed(Key::F9) {
                state.queue_action(IdeAction::StartDebugging);
            } else if i.key_pressed(Key::F10) {
                state.queue_action(IdeAction::StepOver);
            } else if i.key_pressed(Key::F11) {
                if i.modifiers.shift {
                    state.queue_action(IdeAction::StepOut);
                } else {
                    state.queue_action(IdeAction::StepInto);
                }
            } else if i.key_pressed(Key::F12) {
                state.queue_action(IdeAction::ToggleBreakpoint(state.cursor_line));
            }
        });
    }
}

/// A shortcut written as "Ctrl+Shift+S", shown the platform's way
/// (⇧⌘S on macOS, where Ctrl means ⌘ in this app).
pub fn keys(ctx: &egui::Context, text: &str) -> String {
    let mut modifiers = egui::Modifiers::NONE;
    let mut key = None;
    for token in text.split('+').filter(|t| !t.is_empty()) {
        match token {
            "Ctrl" => modifiers |= egui::Modifiers::COMMAND,
            "Shift" => modifiers |= egui::Modifiers::SHIFT,
            "Alt" => modifiers |= egui::Modifiers::ALT,
            other => key = Key::from_name(other),
        }
    }
    match key {
        Some(key) => ctx.format_shortcut(&egui::KeyboardShortcut::new(modifiers, key)),
        None => text.to_owned(),
    }
}

impl IdePanel for MenuBar {
    fn render(&mut self, ui: &mut egui::Ui, state: &mut IdeAppState) {
        egui::MenuBar::new().ui(ui, |ui| {
            // File Menu
            ui.menu_button("File", |ui| {
                if ui
                    .add(egui::Button::new("New Program").shortcut_text(keys(ui.ctx(), "Ctrl+N")))
                    .clicked()
                {
                    state.queue_action(IdeAction::ShowNewProgramDialog);
                    ui.close();
                }
                if ui
                    .add(egui::Button::new("Open...").shortcut_text(keys(ui.ctx(), "Ctrl+O")))
                    .clicked()
                {
                    state.queue_action(IdeAction::OpenFile(None));
                    ui.close();
                }
                if ui.button("Open Folder…").clicked() {
                    state.queue_action(IdeAction::OpenFolder);
                    ui.close();
                }
                if !state.recent_files.is_empty() {
                    ui.menu_button("Open Recent", |ui| {
                        let recents = state.recent_files.clone();
                        for path in recents {
                            let label = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("Unknown");
                            if ui.button(label).clicked() {
                                state.queue_action(IdeAction::OpenFile(Some(path)));
                                ui.close();
                            }
                        }
                    });
                }
                ui.separator();
                if ui
                    .add(egui::Button::new("Save").shortcut_text(keys(ui.ctx(), "Ctrl+S")))
                    .clicked()
                {
                    state.queue_action(IdeAction::SaveActiveFile);
                    ui.close();
                }
                if ui
                    .add(
                        egui::Button::new("Save As...")
                            .shortcut_text(keys(ui.ctx(), "Ctrl+Shift+S")),
                    )
                    .clicked()
                {
                    state.queue_action(IdeAction::SaveActiveFileAs);
                    ui.close();
                }
                if ui
                    .add(egui::Button::new("Close Tab").shortcut_text(keys(ui.ctx(), "Ctrl+W")))
                    .clicked()
                {
                    state.queue_action(IdeAction::CloseActiveTab);
                    ui.close();
                }
                ui.separator();
                if ui
                    .add(egui::Button::new("Exit").shortcut_text(keys(ui.ctx(), "Ctrl+Q")))
                    .clicked()
                {
                    ui.ctx()
                        .send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
                    ui.close();
                }
            });

            // Edit Menu: every item replays the matching keyboard input
            // into the editor (see `EditCommand`).
            ui.menu_button("Edit", |ui| {
                use super::EditCommand as E;
                let items: [(&str, &str, E); 10] = [
                    ("Undo", "Ctrl+Z", E::Undo),
                    ("Redo", "Ctrl+Y", E::Redo),
                    ("Cut", "Ctrl+X", E::Cut),
                    ("Copy", "Ctrl+C", E::Copy),
                    ("Paste", "Ctrl+V", E::Paste),
                    ("Select All", "Ctrl+A", E::SelectAll),
                    ("Indent", "Tab", E::Indent),
                    ("Outdent", "Shift+Tab", E::Outdent),
                    ("Toggle Line Comment", "Ctrl+/", E::ToggleComment),
                    ("Complete Word", "Ctrl+Space", E::TriggerCompletion),
                ];
                for (i, (label, keys, cmd)) in items.into_iter().enumerate() {
                    if matches!(i, 2 | 6) {
                        ui.separator();
                    }
                    if ui
                        .add(egui::Button::new(label).shortcut_text(self::keys(ui.ctx(), keys)))
                        .clicked()
                    {
                        state.queue_action(IdeAction::Edit(cmd));
                        ui.close();
                    }
                }
                ui.separator();
                if ui
                    .add(egui::Button::new("Find").shortcut_text(keys(ui.ctx(), "Ctrl+F")))
                    .clicked()
                {
                    state.queue_action(IdeAction::ShowFind);
                    ui.close();
                }
                if ui
                    .add(egui::Button::new("Replace").shortcut_text(keys(ui.ctx(), "Ctrl+H")))
                    .clicked()
                {
                    state.queue_action(IdeAction::ShowFindReplaceDialog);
                    ui.close();
                }
                if ui
                    .add(egui::Button::new("Go to Line...").shortcut_text(keys(ui.ctx(), "Ctrl+G")))
                    .clicked()
                {
                    state.queue_action(IdeAction::ShowGoToLineDialog);
                    ui.close();
                }
            });

            // Program Menu
            ui.menu_button("Program", |ui| {
                if ui
                    .add(egui::Button::new("Check Syntax").shortcut_text(keys(ui.ctx(), "F7")))
                    .clicked()
                {
                    state.queue_action(IdeAction::CheckSyntax);
                    ui.close();
                }
                if ui
                    .add(
                        egui::Button::new("Format Source")
                            .shortcut_text(keys(ui.ctx(), "Ctrl+Shift+F")),
                    )
                    .clicked()
                {
                    state.queue_action(IdeAction::FormatSource);
                    ui.close();
                }
                ui.separator();
                if ui
                    .add_enabled(
                        state.device_busy.is_none(),
                        egui::Button::new("Send to Calculator")
                            .shortcut_text(keys(ui.ctx(), "Ctrl+Shift+U")),
                    )
                    .clicked()
                {
                    state.queue_action(IdeAction::SendToCalculator);
                    ui.close();
                }
            });

            // Run Menu
            ui.menu_button("Run", |ui| {
                let is_running = matches!(state.vm_state, VmExecutionState::Running);
                let is_paused = matches!(state.vm_state, VmExecutionState::Paused);
                let is_active = is_running || is_paused;

                let run_label = if is_paused { "Continue" } else { "Start" };
                if ui
                    .add_enabled(
                        !is_running,
                        egui::Button::new(run_label).shortcut_text(keys(ui.ctx(), "F5")),
                    )
                    .clicked()
                {
                    if is_paused {
                        state.queue_action(IdeAction::ContinueExecution);
                    } else {
                        state.queue_action(IdeAction::RunProgram);
                    }
                    ui.close();
                }
                if ui
                    .add_enabled(
                        is_active,
                        egui::Button::new("Stop").shortcut_text(keys(ui.ctx(), "Shift+F5")),
                    )
                    .clicked()
                {
                    state.queue_action(IdeAction::StopProgram);
                    ui.close();
                }
                if ui
                    .add(egui::Button::new("Restart").shortcut_text(keys(ui.ctx(), "Ctrl+F5")))
                    .clicked()
                {
                    state.queue_action(IdeAction::RestartProgram);
                    ui.close();
                }
                ui.separator();
                if ui.add(egui::Button::new("Configure Run...")).clicked() {
                    state.queue_action(IdeAction::ShowRunConfigDialog);
                    ui.close();
                }
                ui.separator();
                ui.label(egui::RichText::new("Engine").small());
                for choice in super::EngineChoice::ALL {
                    if ui
                        .radio(state.engine_choice == choice, choice.label())
                        .clicked()
                    {
                        state.queue_action(IdeAction::ChooseEngine(choice));
                        ui.close();
                    }
                }
                ui.label(egui::RichText::new("Run, Check and Debug on").small());
                for (firmware, title) in [(false, "Native PPL"), (true, "G1 Firmware")] {
                    if ui.radio(state.run_on_firmware == firmware, title).clicked() {
                        state.queue_action(IdeAction::SetRunTarget(firmware));
                        ui.close();
                    }
                }
                if ui.button("FullSystem hardware diagnostics…").clicked() {
                    state.queue_action(IdeAction::ShowResearchDiagnostics);
                    ui.close();
                }
                if state.firmware_backend {
                    ui.separator();
                    ui.label(egui::RichText::new("G1 Firmware calculator").small());
                    for (enabled, title, action) in super::calculator::session_actions(state) {
                        if ui.add_enabled(enabled, egui::Button::new(title)).clicked() {
                            state.queue_action(action);
                            ui.close();
                        }
                    }
                }
            });

            // Debug Menu
            ui.menu_button("Debug", |ui| {
                if ui
                    .add(egui::Button::new("Start Debugging").shortcut_text(keys(ui.ctx(), "F9")))
                    .clicked()
                {
                    state.queue_action(IdeAction::StartDebugging);
                    ui.close();
                }
                if ui
                    .add(egui::Button::new("Continue").shortcut_text(keys(ui.ctx(), "F5")))
                    .clicked()
                {
                    state.queue_action(IdeAction::ContinueExecution);
                    ui.close();
                }
                ui.separator();
                if ui
                    .add(egui::Button::new("Step Into").shortcut_text(keys(ui.ctx(), "F11")))
                    .clicked()
                {
                    state.queue_action(IdeAction::StepInto);
                    ui.close();
                }
                if ui
                    .add(egui::Button::new("Step Over").shortcut_text(keys(ui.ctx(), "F10")))
                    .clicked()
                {
                    state.queue_action(IdeAction::StepOver);
                    ui.close();
                }
                if ui
                    .add(egui::Button::new("Step Out").shortcut_text(keys(ui.ctx(), "Shift+F11")))
                    .clicked()
                {
                    state.queue_action(IdeAction::StepOut);
                    ui.close();
                }
                ui.separator();
                if ui
                    .add(
                        egui::Button::new("Toggle Breakpoint").shortcut_text(keys(ui.ctx(), "F12")),
                    )
                    .clicked()
                {
                    state.queue_action(IdeAction::ToggleBreakpoint(state.cursor_line));
                    ui.close();
                }
            });

            // View Menu
            ui.menu_button("View", |ui| {
                if ui
                    .checkbox(
                        &mut state.show_explorer,
                        format!("Program Explorer ({})", keys(ui.ctx(), "Ctrl+B")),
                    )
                    .clicked()
                {
                    ui.close();
                }
                if ui
                    .checkbox(
                        &mut state.show_calculator,
                        format!("Calculator & Keypad ({})", keys(ui.ctx(), "Ctrl+K")),
                    )
                    .clicked()
                {
                    ui.close();
                }
                if ui
                    .checkbox(
                        &mut state.show_bottom_dock,
                        format!("Bottom Dock ({})", keys(ui.ctx(), "Ctrl+J")),
                    )
                    .clicked()
                {
                    ui.close();
                }
                if ui
                    .checkbox(&mut state.show_compare, "Compare Screens Panel")
                    .clicked()
                {
                    ui.close();
                }
                if ui
                    .checkbox(&mut state.show_status_bar, "Status Bar")
                    .clicked()
                {
                    ui.close();
                }
                ui.separator();
                ui.menu_button("Layout Mode", |ui| {
                    for (mode, title) in [
                        (super::layout::WorkspaceLayout::Split, "Editor + Calculator"),
                        (super::layout::WorkspaceLayout::Editor, "Editor Focus"),
                        (
                            super::layout::WorkspaceLayout::Calculator,
                            "Expanded Calculator",
                        ),
                    ] {
                        if ui.selectable_label(state.layout == mode, title).clicked() {
                            state.queue_action(IdeAction::SetLayout(mode));
                            ui.close();
                        }
                    }
                });
                ui.separator();
                if ui.button("Dock: Output (Alt+1)").clicked() {
                    state.show_bottom_dock = true;
                    state.active_dock_tab = DockTab::Output;
                    ui.close();
                }
                if ui.button("Dock: Problems (Alt+2)").clicked() {
                    state.show_bottom_dock = true;
                    state.active_dock_tab = DockTab::Problems;
                    ui.close();
                }
                if ui.button("Dock: Variables (Alt+3)").clicked() {
                    state.show_bottom_dock = true;
                    state.active_dock_tab = DockTab::Variables;
                    ui.close();
                }
                if ui.button("Dock: Call Stack (Alt+4)").clicked() {
                    state.show_bottom_dock = true;
                    state.active_dock_tab = DockTab::CallStack;
                    ui.close();
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Zoom In").clicked() {
                        state.queue_action(IdeAction::ZoomEditorFont(1));
                    }
                    if ui.button("Zoom Out").clicked() {
                        state.queue_action(IdeAction::ZoomEditorFont(-1));
                    }
                    if ui.button("Reset Font").clicked() {
                        state.queue_action(IdeAction::ZoomEditorFont(0));
                    }
                });
                ui.separator();
                if ui.button("Reset Layout").clicked() {
                    state.reset_layout();
                    ui.close();
                }
            });

            // Tools Menu
            ui.menu_button("Tools", |ui| {
                let idle = state.device_busy.is_none();
                if ui
                    .add_enabled(idle, egui::Button::new("Calculator Status…"))
                    .clicked()
                {
                    state.queue_action(IdeAction::ShowCalculatorStatus);
                    ui.close();
                }
                if ui
                    .add_enabled(idle, egui::Button::new("Compare Screens with Calculator…"))
                    .clicked()
                {
                    state.queue_action(IdeAction::CompareScreens);
                    ui.close();
                }
                if ui.button("Advanced: Program Management…").clicked() {
                    state.queue_action(IdeAction::ManagePrograms);
                    ui.close();
                }
                ui.separator();
                if ui.button("Save Emulator Screenshot…").clicked() {
                    state.queue_action(IdeAction::TakeScreenshot);
                    ui.close();
                }
                ui.separator();
                if ui.button("Calculator Settings...").clicked() {
                    state.queue_action(IdeAction::ShowSettingsDialog);
                    ui.close();
                }
            });

            // Help Menu
            ui.menu_button("Help", |ui| {
                if ui
                    .button(format!(
                        "PPL completion reference · {}",
                        keys(ui.ctx(), "Ctrl+Space")
                    ))
                    .clicked()
                {
                    state.queue_action(IdeAction::Edit(super::EditCommand::TriggerCompletion));
                    ui.close();
                }
                if ui.button("Keyboard Shortcuts").clicked() {
                    state.queue_action(IdeAction::ShowShortcuts);
                    ui.close();
                }
                ui.separator();
                if ui
                    .button("Diagnostics…")
                    .on_hover_text(
                        "Logs, crash reports, engine state and debug info for a bug report",
                    )
                    .clicked()
                {
                    state.queue_action(IdeAction::ShowDiagnostics);
                    ui.close();
                }
                if ui.button("About HP Prime Emulator").clicked() {
                    state.queue_action(IdeAction::ShowAboutDialog);
                    ui.close();
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_focused_firmware_calculator_keeps_ide_shortcuts_away() {
        let ctx = egui::Context::default();
        let menu = MenuBar;
        let mut state = IdeAppState {
            firmware_backend: true,
            calc_input_focus: true,
            ..Default::default()
        };
        let press = |key, modifiers| egui::RawInput {
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            modifiers,
            ..Default::default()
        };
        for (key, m) in [
            (Key::S, egui::Modifiers::COMMAND),
            (Key::N, egui::Modifiers::COMMAND),
            (Key::F5, egui::Modifiers::NONE),
            (Key::F7, egui::Modifiers::NONE),
        ] {
            let _ = ctx.run(press(key, m), |ctx| menu.handle_shortcuts(ctx, &mut state));
            assert!(state.take_actions().is_empty(), "{key:?}");
        }
        let _ = ctx.run(press(Key::F5, egui::Modifiers::SHIFT), |ctx| {
            menu.handle_shortcuts(ctx, &mut state)
        });
        assert_eq!(state.take_actions(), vec![IdeAction::StopProgram]);
        // The editor owns the keyboard again: IDE shortcuts work.
        state.calc_input_focus = false;
        let _ = ctx.run(press(Key::S, egui::Modifiers::COMMAND), |ctx| {
            menu.handle_shortcuts(ctx, &mut state)
        });
        assert_eq!(state.take_actions(), vec![IdeAction::SaveActiveFile]);
    }

    #[test]
    fn shortcut_labels_follow_the_platform() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::theme::font_definitions());
        let mac = cfg!(target_os = "macos");
        ctx.set_os(if mac {
            egui::os::OperatingSystem::Mac
        } else {
            egui::os::OperatingSystem::Windows
        });
        let _ = ctx.run(Default::default(), |ctx| {
            let save_as = keys(ctx, "Ctrl+Shift+S");
            if mac {
                assert_eq!(save_as, "⇧⌘S");
            } else {
                assert_eq!(save_as, "Ctrl+Shift+S");
            }
            assert_eq!(keys(ctx, "F5"), "F5");
            assert_eq!(keys(ctx, "nonsense+"), "nonsense+");
        });
    }
}
