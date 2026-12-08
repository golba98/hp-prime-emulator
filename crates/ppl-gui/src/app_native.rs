//! Native session presentation and the single keyboard/keypad input owner.
use super::*;
use crate::ide::native::{CatalogEntry, InputOwner, NativeCaller, NativeOperation, NativeView};
use crate::ide::native::{
    expression::EditCommand,
    keys::{self, KeyAction},
};
use crate::keymap::*;
use std::sync::atomic::Ordering;

impl IdeDesktopApp {
    /// Optional observation after a transition has committed. Never drives
    /// execution or requests a repaint; old typed results alone are not proof
    /// that a new operation completed.
    fn trace_native_checkpoint(&mut self, transition: &str) {
        if std::env::var_os("PPL_IDE_INPUT_TRACE").is_none() {
            return;
        }
        let mut snapshot = self.native_input_snapshot();
        snapshot.as_object_mut().unwrap().remove("trace");
        self.state.native.record(serde_json::json!({
            "action":"state_checkpoint", "transition":transition,
            "vm_state":self.state.vm_state.label(),
            "pending_operation":self.state.native.operation.is_some(),
            "calculator_focus":self.state.calc_input_focus,
            "state":snapshot,
        }));
    }
    /// A rejected or superseded compile never became a VM operation. Retire
    /// its UI ownership so the caller remains usable without a fake result.
    pub(super) fn retire_native_compile(&mut self, reason: &str) {
        self.state.native.operation.take();
        self.state.native.outcome_handled = true;
        self.state.native.last_outcome = Some(serde_json::json!({
            "status": "blocked", "reason": reason
        }));
        self.state.native.set_view(self.state.native.caller.view());
        self.release_native_input();
        self.state.vm_state = crate::ide::VmExecutionState::Idle;
        self.native_vm_state = crate::ide::VmExecutionState::Idle;
        self.state.status_message = reason.into();
        self.controller.shared.notify_redraw();
    }

    fn catalog_editor_index(&mut self, entry: &CatalogEntry) -> Option<usize> {
        if let Some(tab) = entry.tab {
            return self.editor.index_of(tab);
        }
        let source = self
            .controller
            .session_snapshot()
            .programs
            .get(&entry.file)?
            .clone();
        if ppl_engine::source::hash(source.as_bytes()) != entry.source_sha256 {
            return None;
        }
        self.editor
            .new_tab(format!("{}.hpprgm", entry.file), source);
        Some(self.editor.active_tab_index)
    }
    pub(crate) fn refresh_native_catalog(&mut self) {
        let old = self
            .state
            .native
            .catalog
            .get(self.state.native.selected)
            .map(|e| (e.tab, e.file.clone(), e.name.clone()));
        let active = self.editor.active_tab().map(|t| t.id);
        let mut catalog = Vec::new();
        for tab in &mut self.editor.tabs {
            tab.sync();
            let revision = tab.revision();
            let hash = ppl_engine::source::hash(tab.content.as_bytes());
            for function in &tab.doc.analysis().symbols.functions {
                if function.exported {
                    catalog.push(CatalogEntry {
                        tab: Some(tab.id),
                        revision,
                        file: tab.title.clone(),
                        name: function.name.clone(),
                        params: function.params.len(),
                        source_sha256: hash.clone(),
                    });
                }
            }
        }
        let programs = self.controller.session_snapshot().programs;
        if programs != self.installed_catalog_sources {
            self.installed_catalog_entries.clear();
            for (name, source) in &programs {
                let (ast, diagnostics) = ppl_syntax::parse(source);
                if diagnostics.has_errors() {
                    continue;
                }
                for item in ast.items {
                    if let ppl_syntax::ast::Item::Function(function) = item {
                        if function.exported {
                            self.installed_catalog_entries.push(CatalogEntry {
                                tab: None,
                                revision: 0,
                                file: name.clone(),
                                name: function.name.name,
                                params: function.params.len(),
                                source_sha256: ppl_engine::source::hash(source.as_bytes()),
                            });
                        }
                    }
                }
            }
            self.installed_catalog_sources = programs;
        }
        for entry in &self.installed_catalog_entries {
            if !catalog
                .iter()
                .any(|open| open.name == entry.name && open.source_sha256 == entry.source_sha256)
            {
                catalog.push(entry.clone());
            }
        }
        if catalog != self.state.native.catalog {
            self.state.native.selected = old
                .and_then(|key| {
                    catalog
                        .iter()
                        .position(|e| (e.tab, e.file.clone(), e.name.clone()) == key)
                })
                .or_else(|| catalog.iter().position(|e| e.tab == active))
                .unwrap_or(0);
            self.state.native.catalog = catalog;
            self.state.native.touch_view();
        }
    }

    fn ide_modal_open(&self) -> bool {
        self.dialogs.has_open()
            || self.calc_status_open
            || self.program_manager.open
            || !matches!(self.send.stage, crate::ide::send::SendStage::Idle)
    }

    pub(crate) fn native_input_owner(&self) -> InputOwner {
        if self.ide_modal_open() {
            return InputOwner::IdeModal;
        }
        if self.state.firmware_backend {
            return if self.state.calc_input_focus {
                InputOwner::Firmware
            } else {
                InputOwner::Editor
            };
        }
        let focused = self.state.calc_input_focus
            || self.state.layout == crate::ide::layout::WorkspaceLayout::Calculator;
        if !focused {
            return InputOwner::Editor;
        }
        if self
            .controller
            .shared
            .active_dialog
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
        {
            return InputOwner::CalculatorModal;
        }
        if focused
            && (self.controller.worker_alive()
                || self.native_stopping
                || matches!(
                    self.state.vm_state,
                    crate::ide::VmExecutionState::Running | crate::ide::VmExecutionState::Paused
                )
                || self.native_compile.as_ref().is_some_and(|j| j.run))
        {
            InputOwner::Program
        } else if focused {
            InputOwner::NativeIdle
        } else {
            InputOwner::Editor
        }
    }

    pub(crate) fn native_input_snapshot(&self) -> serde_json::Value {
        use ppl_vm::host::Dialog;
        let active = self
            .controller
            .shared
            .active_dialog
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let active_dialog = active.as_ref().map(|dialog| match dialog {
            Dialog::Matrix(matrix) => serde_json::json!({"kind":"matrix","title":matrix.title,
                "rows":matrix.rows,"cols":matrix.cols,"cells":matrix.cells,"read_only":matrix.read_only,
                "error":matrix.error,"focus":matrix.focus}),
            Dialog::List { title, items, .. } => serde_json::json!({"kind":"list","title":title,"items":items}),
            Dialog::MessageChoice { text, ok_cancel } => serde_json::json!({"kind":"message_choice","text":text,"ok_cancel":ok_cancel}),
            Dialog::Message { text } => serde_json::json!({"kind":"message","text":text}),
            Dialog::Choose { title, items, current } => serde_json::json!({"kind":"choose","title":title,"items":items,"current":current}),
            Dialog::Input { title, fields, error, focus, .. } => serde_json::json!({"kind":"input","title":title,"error":error,"focus":focus,
                "fields":fields.iter().map(|f| serde_json::json!({"label":f.label,"current":f.current,"string_only":f.string_only})).collect::<Vec<_>>() }),
        });
        drop(active);
        let session = self.controller.session_snapshot();
        serde_json::json!({
            "home_settings":self.native_tools.home_settings_snapshot(&session.settings),
            "view":self.state.native.view, "caller":self.state.native.caller,
            "owner":self.native_input_owner(), "home_input":self.state.native.home_input,
            "app_title":self.state.native.app_title,"status_clock":self.state.native.status_clock,
            "presentation":self.state.native.presentation,"history":self.state.native.history,"history_position":self.state.native.history_position,"history_result":self.state.native.history_result,"history_viewer":self.state.native.history_viewer.as_ref().map(|v|serde_json::json!({"x":v.x,"y":v.y})),"cursor":self.state.native.editor.cursor(),"selection":self.state.native.editor.selection(),"shifted":self.state.native.shifted,"alpha":format!("{:?}",self.state.native.alpha),"sleeping":self.state.native.sleeping,"user_mode":self.state.native.user_keys.mode.indicator(), "run_id":self.state.native.run_id,
            "input_epoch":self.controller.shared.input_epoch.load(Ordering::Acquire),
            "view_epoch":self.state.native.input_epoch,"view_generation":self.native_display_generation(),
            "active_dialog":active_dialog,"worker_active":self.controller.worker_alive(),
            "session_alive":self.controller.session_alive(),"session_generation":session.generation,
            "ans":session.globals.get("Ans").map(crate::ide::native::portable_json),
            "last_value":session.last_value.as_ref().map(crate::ide::native::portable_json),
            "last_outcome":self.state.native.last_outcome,
            "queue_len":self.controller.shared.key_queue.lock().unwrap_or_else(|e| e.into_inner()).len(),
            "held_keys":self.controller.shared.held_keys.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().collect::<Vec<_>>(),
            "catalog":self.state.native.catalog.iter().map(|e| serde_json::json!({"tab":format!("{:?}",e.tab),"name":e.name,"file":e.file,"revision":e.revision,"source_sha256":e.source_sha256})).collect::<Vec<_>>(),
            "selected":self.state.native.selected,"trace":self.state.native.trace,
        })
    }

    pub(super) fn trace_native(
        &mut self,
        origin: &str,
        press: Option<KeyPress>,
        owner: InputOwner,
        action: &str,
    ) {
        let active = self
            .controller
            .shared
            .active_dialog
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|d| format!("{d:?}"));
        self.state.native.record(serde_json::json!({"origin":origin,"owner":owner,"consumed":true,
            "hp_code":press.and_then(|p|p.code),"text":press.and_then(|p|p.ch).map(|c|c.to_string()),
            "action":action,"backend":"native","waiting_state":active,
            "input_epoch":self.controller.shared.input_epoch.load(Ordering::Acquire),
            "source":self.running.as_ref().map(|r|r.file.name.clone()),
            "module_namespace":self.running.as_ref().map(|r|r.namespace.clone()),
            "source_sha256":self.running.as_ref().map(|r|ppl_engine::source::hash(r.file.text.as_bytes())),
            "vm_state":self.state.vm_state.label(),
        }));
    }

    pub(super) fn release_native_input(&mut self) {
        self.keypad.release(&mut self.state);
        self.state.clear_held_keys();
        self.state.key_events.clear();
        self.state.key_transitions.clear();
        self.controller.shared.clear_held_keys();
        self.controller.shared.set_touch(None);
        self.controller
            .shared
            .key_queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.controller
            .shared
            .input_epoch
            .fetch_add(1, Ordering::AcqRel);
    }

    pub(crate) fn focus_native_calculator(&mut self, ctx: &egui::Context) {
        self.state.calc_input_focus = true;
        ctx.memory_mut(|memory| {
            if let Some(id) = memory.focused() {
                memory.surrender_focus(id);
            }
        });
    }

    pub(super) fn set_native_view(&mut self, view: NativeView, ctx: &egui::Context) {
        self.state.native.set_view(view);
        self.release_native_input();
        self.focus_native_calculator(ctx);
        self.state.vm_state = crate::ide::VmExecutionState::Idle;
        self.native_vm_state = crate::ide::VmExecutionState::Idle;
        self.state.status_message = match view {
            NativeView::Home => "Native Home",
            NativeView::Catalog => "Native Programs",
            _ => "Native calculator",
        }
        .into();
        self.update_display_texture(ctx);
        ctx.request_repaint();
        self.trace_native_checkpoint("view_changed");
    }

    pub(crate) fn native_back(&mut self, ctx: &egui::Context) {
        if self.dismiss_native_catalog_program(ctx) {
            return;
        }
        if self.finish_math_entry(false, ctx) {
            return;
        }
        if self.state.firmware_backend
            || self.controller.worker_alive()
            || self.native_compile.as_ref().is_some_and(|j| j.run)
        {
            return;
        }
        // The G1 leaves alpha entry, locked or not, on Esc.
        self.state.native.alpha = keys::AlphaMode::Off;
        if self.state.native.history_viewer.take().is_some()
            || self.state.native.history_position.take().is_some()
        {
            self.state.native.touch_view();
            ctx.request_repaint();
            return;
        }
        let target = match self.state.native.view {
            NativeView::ProgramOutput | NativeView::Error => self.state.native.caller.view(),
            NativeView::Catalog => NativeView::Home,
            NativeView::Home => {
                self.state.native.edit(|e| e.set_text(""));
                NativeView::Home
            }
        };
        let leaving_run = matches!(
            self.state.native.view,
            NativeView::ProgramOutput | NativeView::Error
        );
        self.state.native.outcome_handled = true;
        self.set_native_view(target, ctx);
        // The run was started from the IDE over the firmware calculator.
        if leaving_run {
            self.return_to_firmware(ctx);
        }
    }

    pub(crate) fn route_native_press(
        &mut self,
        press: KeyPress,
        origin: &str,
        ctx: &egui::Context,
    ) {
        if self.state.firmware_backend {
            return;
        }
        if origin != "keyboard" && self.native_tools.page.is_none() {
            self.focus_native_calculator(ctx);
        }
        let owner = self.native_input_owner();
        self.state.input_owner = owner;
        if owner == InputOwner::IdeModal {
            if press.code == Some(KEY_ESC) {
                if !self.dialogs.cancel_top() {
                    if self.calc_status_open {
                        self.calc_status_open = false;
                    } else if self.program_manager.open {
                        self.program_manager.open = false;
                    } else {
                        self.cancel_send_dialog_escape();
                    }
                }
                self.trace_native(origin, Some(press), owner, "ide_modal_escape");
            }
            return;
        }
        // The Home error box takes the keys: OK (Enter), Esc or ON closes it.
        if self.state.native.message_box.is_some() && self.native_tools.page.is_none() {
            if matches!(press.code, Some(KEY_ESC | KEY_ENTER | KEY_ON)) {
                self.state.native.message_box = None;
                self.state.native.touch_view();
                ctx.request_repaint();
            }
            return;
        }
        if press.code == Some(KEY_ON)
            && matches!(owner, InputOwner::CalculatorModal | InputOwner::Program)
        {
            self.trace_native(origin, Some(press), owner, "on_interrupt");
            self.handle_action(IdeAction::StopProgram, ctx);
            return;
        }
        if owner == InputOwner::CalculatorModal {
            if let Some(code) = press.code {
                if code == KEY_SHIFT {
                    self.state.native.shifted = !self.state.native.shifted;
                    return;
                }
                let shifted = std::mem::take(&mut self.state.native.shifted);
                if code == KEY_ALPHA {
                    self.state.native.shifted = self
                        .state
                        .native
                        .alpha
                        .press_key(shifted, self.state.native.alpha_default_lower);
                    return;
                }
                if let Some(lower) = self.state.native.alpha.consume(shifted) {
                    if let Some(text) = keys::alpha_character(code, lower) {
                        self.controller
                            .shared
                            .push_dialog_event(crate::dialog::DialogEvent::Text(text));
                        return;
                    }
                }
                let event = match keys::resolve_key(code, shifted) {
                    Some(KeyAction::Insert(text)) => {
                        Some(crate::dialog::DialogEvent::Text(text.into()))
                    }
                    Some(KeyAction::Polar) => Some(crate::dialog::DialogEvent::Text("∠".into())),
                    Some(KeyAction::Sexagesimal) => Some(crate::dialog::DialogEvent::Sexagesimal),
                    Some(KeyAction::Fraction) => Some(crate::dialog::DialogEvent::Template(
                        crate::ide::native::expression::TemplateKind::Fraction,
                    )),
                    Some(KeyAction::AppVariable) => Some(crate::dialog::DialogEvent::Text(
                        self.native_independent_variable().into(),
                    )),
                    Some(KeyAction::Template(template)) => {
                        Some(crate::dialog::DialogEvent::Template(template))
                    }
                    Some(KeyAction::Edit(command)) => {
                        Some(crate::dialog::DialogEvent::Edit(command))
                    }
                    Some(KeyAction::Sign) => Some(crate::dialog::DialogEvent::Sign),
                    Some(KeyAction::Copy) => Some(crate::dialog::DialogEvent::Copy),
                    Some(KeyAction::Paste) => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                        return;
                    }
                    _ => None,
                };
                if let Some(event) = event {
                    self.controller.shared.push_dialog_event(event);
                    ctx.request_repaint();
                    return;
                }
            }
        }
        if self.model_task.is_some()
            && (self.native_tools.is_statistics_page() || self.native_tools.is_geometry_page())
        {
            if press.code == Some(KEY_ESC) {
                self.handle_action(IdeAction::StopProgram, ctx);
            }
            self.trace_native(origin, Some(press), owner, "statistics_calculation_input");
            ctx.request_repaint();
            return;
        }
        if matches!(owner, InputOwner::CalculatorModal | InputOwner::Program) {
            self.trace_native(origin, Some(press), owner, "forwarded_to_program");
            self.controller.shared.push_key_press(press);
            ctx.request_repaint();
            return;
        }
        if owner != InputOwner::NativeIdle {
            return;
        }
        self.trace_native(origin, Some(press), owner, "native_view_input");
        if self.state.native.sleeping {
            if press.code == Some(KEY_ON) {
                self.state.native.sleeping = false;
                self.state.native.touch_view();
                ctx.request_repaint();
            }
            return;
        }
        if let Some(ch) = press.ch {
            if self.state.native.history_viewer.is_some()
                || self.native_tools.spreadsheet_tool_picker_open()
            {
                return;
            }
            let shifted = std::mem::take(&mut self.state.native.shifted);
            let lower = self.state.native.alpha.consume(shifted);
            self.state.native.user_keys.mode.consume();
            let text = if ch.is_ascii_alphabetic() {
                match lower {
                    Some(true) => ch.to_ascii_lowercase().to_string(),
                    Some(false) => ch.to_ascii_uppercase().to_string(),
                    None => ch.to_string(),
                }
            } else {
                ch.to_string()
            };
            if self.native_tools.gallery_text(&text) {
                ctx.request_repaint();
                return;
            }
            if self.state.native.view == NativeView::Home {
                self.state.native.edit(|e| e.type_text(&text));
            }
            ctx.request_repaint();
            return;
        }
        let Some(code) = press.code else {
            return;
        };
        if self.dispatch_native_user_key(code, ctx) {
            return;
        }
        if code == KEY_SHIFT {
            self.state.native.shifted = !self.state.native.shifted;
            self.state.native.touch_view();
            ctx.request_repaint();
            return;
        }
        let shifted = std::mem::take(&mut self.state.native.shifted);
        if code == KEY_ALPHA {
            self.state.native.shifted = self
                .state
                .native
                .alpha
                .press_key(shifted, self.state.native.alpha_default_lower);
            self.state.native.touch_view();
            ctx.request_repaint();
            return;
        }
        if let Some(lower) = self.state.native.alpha.consume(shifted) {
            if let Some(text) = keys::alpha_character(code, lower) {
                if self.native_tools.gallery_text(&text) {
                    // Application Library owns type-to-highlight, including Alpha keys.
                } else if self.native_tools.page.is_some() {
                    ctx.input_mut(|i| i.events.push(egui::Event::Text(text)));
                } else if self.state.native.view == NativeView::Home {
                    self.state.native.edit(|e| e.insert_math_token(&text));
                }
                ctx.request_repaint();
                return;
            }
        }
        let Some(mut action) = keys::resolve_key(code, shifted) else {
            return;
        };
        if action == KeyAction::AppVariable {
            action = KeyAction::Insert(self.native_independent_variable());
        }
        let spreadsheet_inline =
            self.spreadsheet_math_entry() && self.native_tools.is_spreadsheet_page();
        let spreadsheet_picker = self.native_tools.spreadsheet_tool_picker_open();
        if spreadsheet_inline
            && !spreadsheet_picker
            && self.spreadsheet_cell_math_entry()
            && action == KeyAction::Tool(keys::Tool::Menu)
        {
            self.native_tools.spreadsheet_open_command_picker(true);
            ctx.request_repaint();
            return;
        }
        if !((self.function_numeric_math_entry().is_some()
            && self.native_tools.is_function_numeric_page())
            || (spreadsheet_inline && !spreadsheet_picker)
            || (self.graph_math_entry()
                && self.native_tools.is_graph_symbolic_page()
                && !self.native_tools.graph_symbolic_menu()))
            && self.native_tools.page.is_some()
            && self.route_native_tool_action(action, ctx)
        {
            return;
        }
        if self.state.native.history_viewer.is_some() {
            match action {
                KeyAction::History(d) => {
                    let dy = match (shifted, d) {
                        (true, -1) => i64::MIN,
                        (true, 1) => i64::MAX,
                        _ => i64::from(d) * 8,
                    };
                    self.state.native.scroll_history_viewer(0, dy);
                }
                KeyAction::Edit(EditCommand::Left(_)) => {
                    self.state.native.scroll_history_viewer(-24, 0)
                }
                KeyAction::Edit(EditCommand::Right(_)) => {
                    self.state.native.scroll_history_viewer(24, 0)
                }
                KeyAction::Back | KeyAction::On | KeyAction::Evaluate => {
                    self.state.native.history_viewer = None;
                }
                KeyAction::Home | KeyAction::Tool(_) => {
                    self.state.native.history_viewer = None;
                }
                _ => return,
            }
            if !matches!(action, KeyAction::Home | KeyAction::Tool(_)) {
                self.state.native.touch_view();
                ctx.request_repaint();
                return;
            }
        }
        match action {
            KeyAction::Programs => {
                self.native_tools
                    .open(crate::ide::native_tools::Page::Programs);
                return;
            }
            KeyAction::On => {
                self.native_back(ctx);
                return;
            }
            KeyAction::Off => {
                self.state.native.sleeping = true;
                self.release_native_input();
            }
            KeyAction::Back => {
                self.native_back(ctx);
                return;
            }
            KeyAction::Home => {
                self.switch_native_environment(false, ctx);
                return;
            }
            KeyAction::Tool(tool) => self.state.native.pending_tool = Some(tool),
            KeyAction::Copy => self.native_clipboard(ctx, false),
            KeyAction::Paste => ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste),
            KeyAction::History(delta) if self.state.native.view == NativeView::Catalog => {
                self.state.native.selected = if delta < 0 {
                    self.state.native.selected.saturating_sub(1)
                } else {
                    (self.state.native.selected + 1)
                        .min(self.state.native.catalog.len().saturating_sub(1))
                };
            }
            KeyAction::Evaluate if self.state.native.view == NativeView::Catalog => {
                self.run_native_selected(ctx);
                return;
            }
            _ if self.state.native.view != NativeView::Home => {}
            KeyAction::Insert("▶") => self.state.native.store_to_variable(),
            KeyAction::Insert(text) => self.state.native.edit(|e| e.insert_math_token(text)),
            KeyAction::Polar => self.native_polar_key(),
            KeyAction::Sexagesimal => self.native_sexagesimal_key(),
            KeyAction::Fraction => {
                self.native_fraction_key();
            }
            KeyAction::AppVariable => unreachable!("contextual variable resolved before dispatch"),
            KeyAction::Template(template) => {
                if self.state.native.presentation.entry
                    == crate::ide::native::presentation::EntryMode::Algebraic
                    && template == crate::ide::native::expression::TemplateKind::Power
                {
                    self.state.native.edit(|e| e.insert("^"));
                } else {
                    self.state.native.edit(|e| e.insert_template(template))
                }
            }
            KeyAction::Edit(edit) => {
                self.native_edit_command(ctx, edit);
            }
            KeyAction::History(delta) => {
                if shifted {
                    self.state.native.history_jump(delta < 0);
                } else {
                    self.state
                        .native
                        .editor
                        .sync_external(&self.state.native.home_input);
                    if self.state.native.history_position.is_some()
                        || self.state.native.presentation.entry
                            == crate::ide::native::presentation::EntryMode::Algebraic
                        || !self.state.native.editor.vertical_field(delta > 0)
                    {
                        self.state.native.history_move(delta);
                    }
                }
            }
            KeyAction::Sign => self.state.native.edit(|e| e.toggle_sign()),
            KeyAction::Evaluate => {
                if self.state.native.history_position.is_some() {
                    self.state.native.copy_history_to_entry();
                    ctx.request_repaint();
                    return;
                }
                self.submit_native_home(ctx);
                return;
            }
            KeyAction::Approximate => {
                let expression = self.state.native.home_input.clone();
                self.state
                    .native
                    .edit(|e| e.set_text(&format!("APPROX({expression})")));
                self.submit_native_home(ctx);
                return;
            }
            KeyAction::None | KeyAction::Shift | KeyAction::Alpha => {}
        }
        self.state.native.touch_view();
        ctx.request_repaint();
    }

    fn native_clipboard(&mut self, ctx: &egui::Context, cut: bool) {
        if self.state.native.view != NativeView::Home {
            return;
        }
        self.state
            .native
            .editor
            .sync_external(&self.state.native.home_input);
        let selected = self.state.native.editor.selected_text();
        if let Some(text) = self.state.native.history_text() {
            ctx.copy_text(text.to_string());
            return;
        }
        if !selected.is_empty() {
            ctx.copy_text(selected);
            if cut {
                self.state.native.edit(|e| {
                    e.cut();
                });
            }
        }
    }
    /// Returns true only when the focused Native Home document owns the edit.
    fn native_edit_command(&mut self, ctx: &egui::Context, command: EditCommand) -> bool {
        if self.state.native.view != NativeView::Home {
            return false;
        }
        if self.state.native.history_viewer.is_some() {
            match command {
                EditCommand::Left(_) => self.state.native.scroll_history_viewer(-24, 0),
                EditCommand::Right(_) => self.state.native.scroll_history_viewer(24, 0),
                _ => {}
            }
        } else if self.state.native.history_position.is_some()
            && matches!(command, EditCommand::Delete | EditCommand::Backspace)
        {
            self.state.native.delete_history_item();
        } else if self.state.native.history_position.is_some()
            && matches!(command, EditCommand::Left(_) | EditCommand::Right(_))
        {
            // The G1 keeps the selected history item; these keys do nothing.
        } else {
            let algebraic = self.state.native.presentation.entry
                == crate::ide::native::presentation::EntryMode::Algebraic;
            self.state.native.edit(|e| {
                if algebraic {
                    e.apply_linear(command)
                } else {
                    e.apply(command)
                }
            });
        }
        ctx.request_repaint();
        true
    }
    pub(crate) fn route_native_pointer(&mut self, ctx: &egui::Context) {
        if self.state.firmware_backend
            || self.native_input_owner() != InputOwner::NativeIdle
            || self.state.native.sleeping
        {
            return;
        }
        let (pressed, down, pos, shift, double) = ctx.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.interact_pos(),
                i.modifiers.shift,
                i.pointer
                    .button_double_clicked(egui::PointerButton::Primary),
            )
        });
        let touch = pos.and_then(|p| self.display.project_pointer_pos(p));
        if self.state.native.history_viewer.is_some() {
            let generation = self.state.native.view_generation;
            if pressed
                && down
                && touch.is_some_and(|p| {
                    p.y >= 220 && crate::ide::native::chrome::softkey_index(p.x) == 5
                })
            {
                self.state.native.history_viewer = None;
                self.state.native.touch_view();
            } else {
                self.state
                    .native
                    .drag_history_viewer(touch.filter(|_| down), pressed);
            }
            if self.state.native.view_generation != generation {
                ctx.request_repaint();
            }
            return;
        }
        let Some(touch) = touch.filter(|_| down) else {
            return;
        };
        match self.state.native.view {
            NativeView::Catalog if pressed && (29..205).contains(&touch.y) => {
                let first = self.state.native.selected.saturating_sub(7);
                let index = first + ((touch.y - 29) / 22) as usize;
                if index < self.state.native.catalog.len() {
                    self.state.native.selected = index;
                    if double {
                        self.run_native_selected(ctx);
                    }
                }
            }
            NativeView::Home if self.state.native.message_box.is_some() => {
                // Only OK, the last menu key, answers the error box.
                if pressed
                    && touch.y >= 220
                    && crate::ide::native::chrome::softkey_index(touch.x) == 5
                {
                    self.state.native.message_box = None;
                    self.state.native.touch_view();
                }
            }
            NativeView::Home if touch.y >= 220 && pressed => {
                let key = crate::ide::native::chrome::softkey_index(touch.x);
                match key {
                    0 => self.state.native.store_to_variable(),
                    1 if self.state.native.cas_mode => self.native_cas_simplify(ctx),
                    2 if self.state.native.cas_mode => self.state.native.edit(|e| e.insert("=")),
                    // Copy and Show exist only while a history item is selected.
                    4 if self.state.native.history_position.is_some() => {
                        self.state.native.copy_history_to_entry()
                    }
                    5 if self.state.native.history_position.is_some() => {
                        self.state.native.show_history()
                    }
                    _ => {}
                }
            }
            NativeView::Home if touch.y >= self.state.native.entry_top() => {
                let byte = self.state.native.editor_byte_at_position(touch.x, touch.y);
                let textbook = self.state.native.presentation.entry
                    == crate::ide::native::presentation::EntryMode::Textbook;
                self.state.native.edit(|editor| {
                    if textbook {
                        editor.set_textbook_cursor(byte, shift || !pressed);
                    } else {
                        editor.set_cursor(byte, shift || !pressed);
                    }
                });
            }
            NativeView::Home
                if pressed
                    && (crate::ide::native::chrome::HEADER_BOTTOM
                        ..self.state.native.entry_top())
                        .contains(&touch.y) =>
            {
                if let Some((index, result)) = self.state.native.history_hit_test(touch.x, touch.y)
                {
                    let same = self.state.native.history_position == Some(index)
                        && self.state.native.history_result == result;
                    // A touch selects among the rows shown; they stay put.
                    if self.state.native.history_position.is_none() {
                        self.state.native.history_view_end = 0;
                    }
                    self.state.native.history_position = Some(index);
                    self.state.native.history_result = result;
                    self.state.native.reveal_history_selection();
                    if same || double {
                        self.state.native.copy_history_to_entry();
                    }
                }
            }
            _ => {}
        }
        self.state.native.touch_view();
        ctx.request_repaint();
    }

    fn native_cas_simplify(&mut self, ctx: &egui::Context) {
        if !self.state.native.home_input.is_empty() {
            self.state.native.edit(|editor| {
                editor.insert("simplify()");
                editor.set_cursor(editor.cursor() - 1, false);
            });
        } else if let Some(operand) = self.state.native.cas_simplify_operand() {
            self.handle_native_tool_request(
                crate::ide::native_tools::Request::Cas(format!("simplify({operand})")),
                ctx,
            );
        }
    }

    fn native_polar_key(&mut self) {
        use crate::ide::native::AnswerPresentation;
        use crate::ide::native::polar_display;
        if !self.state.native.home_input.is_empty() || self.state.native.history.is_empty() {
            self.state.native.edit(|editor| editor.insert("∠"));
            return;
        }
        let settings = self.controller.session_snapshot().settings;
        let index = self
            .state
            .native
            .history_position
            .unwrap_or(self.state.native.history.len() - 1);
        let entry = &mut self.state.native.history[index];
        let value = entry.typed_result.as_ref().and_then(polar_display::value);
        let Some(value) = value else {
            self.state.status_message = "Polar display requires a numeric result".into();
            return;
        };
        if entry.presentation == Some(AnswerPresentation::Polar) {
            entry.result = value
                .with_presentation(ppl_math::ComplexPresentation::Rectangular)
                .format(settings.format());
            entry.presentation = Some(AnswerPresentation::Decimal);
        } else {
            match polar_display::format(value, &settings) {
                Ok(result) => {
                    entry.result = result;
                    entry.presentation = Some(AnswerPresentation::Polar);
                }
                Err(error) => self.state.status_message = error,
            }
        }
        self.state.native.touch_view();
    }

    fn native_sexagesimal_key(&mut self) {
        use crate::ide::native::{AnswerPresentation, sexagesimal};
        if !self.state.native.home_input.is_empty() || self.state.native.history.is_empty() {
            self.state.native.edit(sexagesimal::insert_unit);
            return;
        }
        let index = self
            .state
            .native
            .history_position
            .unwrap_or(self.state.native.history.len() - 1);
        let entry = &mut self.state.native.history[index];
        let decimal = entry
            .typed_result
            .as_ref()
            .filter(|value| value["type"] == "real")
            .and_then(|value| value["value"].as_str());
        let Some(decimal) = decimal else {
            self.state.status_message = "Hexagesimal display requires a real-valued result".into();
            return;
        };
        let Some(decimal_value) = ppl_math::Real::parse(decimal) else {
            self.state.status_message = "Saved result contains an invalid real value".into();
            return;
        };
        if entry.presentation == Some(AnswerPresentation::Sexagesimal) {
            entry.result =
                decimal_value.format(self.controller.session_snapshot().settings.format());
            entry.presentation = Some(AnswerPresentation::Decimal);
        } else {
            match sexagesimal::format_decimal(decimal) {
                Ok(result) => {
                    entry.result = result;
                    entry.presentation = Some(AnswerPresentation::Sexagesimal);
                }
                Err(error) => self.state.status_message = error,
            }
        }
        self.state.native.touch_view();
    }

    fn native_fraction_key(&mut self) {
        if !self.state.native.home_input.is_empty() || self.state.native.history.is_empty() {
            self.state.native.edit(|e| {
                e.insert_template(crate::ide::native::expression::TemplateKind::Fraction)
            });
            return;
        }
        let index = self
            .state
            .native
            .history_position
            .unwrap_or(self.state.native.history.len() - 1);
        let entry = &mut self.state.native.history[index];
        let decimal = entry
            .typed_result
            .as_ref()
            .filter(|value| value["type"] == "real")
            .and_then(|value| value["value"].as_str());
        let Some(decimal) = decimal else {
            self.state.status_message = "Fraction display requires a real-valued result".into();
            return;
        };
        let Some(display) =
            crate::ide::native::decimal_display::FractionDisplay::from_decimal(decimal)
        else {
            self.state.status_message =
                "This decimal exceeds the exact fraction display range".into();
            return;
        };
        use crate::ide::native::AnswerPresentation;
        let (presentation, result) = match entry.presentation {
            Some(AnswerPresentation::CommonFraction) if display.common != display.mixed => {
                (AnswerPresentation::MixedFraction, display.mixed)
            }
            Some(AnswerPresentation::CommonFraction | AnswerPresentation::MixedFraction) => {
                (AnswerPresentation::Decimal, decimal.to_owned())
            }
            _ => (AnswerPresentation::CommonFraction, display.common),
        };
        entry.result = result;
        entry.presentation = Some(presentation);
        self.state.native.touch_view();
    }

    fn native_independent_variable(&self) -> &'static str {
        use crate::ide::native_apps::GraphKind;
        if self.state.native.cas_mode && self.math_entry.is_none() {
            return "x";
        }
        match self
            .native_tools
            .memory
            .graphs
            .get(&self.native_tools.memory.selected_app)
            .map(|a| a.kind)
        {
            Some(GraphKind::Parametric) => "T",
            Some(GraphKind::Polar) => "θ",
            Some(GraphKind::Sequence) => "N",
            _ => "X",
        }
    }

    /// Calculator view shortcuts remain active while egui owns a catalog or
    /// settings field. Ordinary text, clipboard and navigation stay with that
    /// field, so dispatch never edits the hidden Home expression.
    fn route_native_tool_keyboard(&mut self, ctx: &egui::Context) {
        if self.native_tools.is_function_view() {
            use crate::ide::native::expression::EditCommand as E;
            let events = ctx.input(|input| input.events.clone());
            let mut consumed = Vec::new();
            for (index, event) in events.iter().enumerate() {
                let snapshot = self.controller.session_snapshot();
                let requests = match event {
                    egui::Event::Text(text) | egui::Event::Paste(text) => {
                        self.native_tools.function_view_text(text, &snapshot)
                    }
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } if !modifiers.alt => {
                        let action = match key {
                            egui::Key::A if modifiers.command => {
                                Some(KeyAction::Edit(E::SelectAll))
                            }
                            egui::Key::ArrowUp => Some(KeyAction::History(-1)),
                            egui::Key::ArrowDown => Some(KeyAction::History(1)),
                            egui::Key::ArrowLeft => Some(KeyAction::Edit(E::Left(false))),
                            egui::Key::ArrowRight => Some(KeyAction::Edit(E::Right(false))),
                            egui::Key::Enter => Some(KeyAction::Evaluate),
                            egui::Key::Escape => Some(if modifiers.shift {
                                KeyAction::Edit(E::Clear)
                            } else {
                                KeyAction::Back
                            }),
                            egui::Key::Backspace => Some(KeyAction::Edit(E::Backspace)),
                            egui::Key::Delete => Some(KeyAction::Edit(E::Delete)),
                            _ => None,
                        };
                        action.and_then(|a| self.native_tools.function_view_action(a, &snapshot))
                    }
                    _ => None,
                };
                if let Some(requests) = requests {
                    consumed.push(index);
                    for request in requests {
                        self.handle_native_tool_request(request, ctx);
                    }
                    ctx.request_repaint();
                }
                if !self.native_tools.is_function_view() {
                    break;
                }
            }
            ctx.input_mut(|input| {
                let mut index = 0;
                input.events.retain(|_| {
                    let keep = !consumed.contains(&index);
                    index += 1;
                    keep
                });
            });
        }
        if self.native_tools.is_statistics_page()
            || self.native_tools.is_geometry_page()
            || self.native_tools.is_spreadsheet_page()
            || self.native_tools.is_graph_symbolic_page()
            || self.native_tools.is_function_numeric_page()
        {
            use crate::ide::native::expression::EditCommand as E;
            let events = ctx.input(|input| input.events.clone());
            let mut consumed = Vec::new();
            let mut opened_editor = false;
            let copy_event = events
                .iter()
                .any(|event| matches!(event, egui::Event::Copy));
            let statistics_summary = self.native_tools.statistics_one_summary_open();
            for (index, event) in events.iter().enumerate() {
                if self.model_task.is_some() {
                    if matches!(
                        event,
                        egui::Event::Key {
                            key: egui::Key::Escape,
                            pressed: true,
                            ..
                        }
                    ) {
                        self.handle_action(IdeAction::StopProgram, ctx);
                    }
                    if matches!(
                        event,
                        egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Key { .. }
                    ) {
                        consumed.push(index);
                    }
                    continue;
                }
                let requests = match event {
                    egui::Event::Paste(text)
                        if self.math_entry.is_none() && self.native_tools.is_spreadsheet_page() =>
                    {
                        self.native_tools.spreadsheet_paste_text(text)
                    }
                    egui::Event::Copy
                        if self.math_entry.is_none() && self.native_tools.is_spreadsheet_page() =>
                    {
                        self.native_tools.spreadsheet_action(KeyAction::Copy)
                    }
                    egui::Event::Copy if self.math_entry.is_none() && statistics_summary => {
                        self.native_tools.statistics_action(KeyAction::Copy)
                    }
                    egui::Event::Text(text) | egui::Event::Paste(text) => {
                        if self.native_tools.graph_symbolic_menu()
                            || self.native_tools.spreadsheet_tool_picker_open()
                        {
                            Some(Vec::new())
                        } else if self.math_entry.is_some() {
                            self.state.native.edit(|editor| editor.type_text(text));
                            Some(Vec::new())
                        } else {
                            if self.native_tools.is_function_numeric_page() {
                                self.native_tools.function_numeric_text(text)
                            } else if self.native_tools.is_geometry_page() {
                                self.native_tools.geometry_text(text)
                            } else if self.native_tools.is_spreadsheet_page() {
                                self.native_tools.spreadsheet_text(text)
                            } else if self.native_tools.is_graph_symbolic_page() {
                                self.native_tools.graph_symbolic_text(text)
                            } else {
                                self.native_tools.statistics_text(text)
                            }
                        }
                    }
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } if !modifiers.alt => {
                        if self.math_entry.is_some() && modifiers.command {
                            if self.native_tools.spreadsheet_tool_picker_open() {
                                consumed.push(index);
                                continue;
                            }
                            match key {
                                egui::Key::A => {
                                    self.native_edit_command(ctx, E::SelectAll);
                                }
                                egui::Key::Z => {
                                    self.native_edit_command(
                                        ctx,
                                        if modifiers.shift { E::Redo } else { E::Undo },
                                    );
                                }
                                egui::Key::Y => {
                                    self.native_edit_command(ctx, E::Redo);
                                }
                                egui::Key::C => {
                                    self.native_clipboard(ctx, false);
                                }
                                egui::Key::X => {
                                    self.native_clipboard(ctx, true);
                                }
                                egui::Key::V => {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                                }
                                _ => continue,
                            }
                            consumed.push(index);
                            continue;
                        }
                        let action = match key {
                            egui::Key::ArrowUp => Some(KeyAction::History(-1)),
                            egui::Key::ArrowDown => Some(KeyAction::History(1)),
                            egui::Key::ArrowLeft => Some(KeyAction::Edit(E::Left(modifiers.shift))),
                            egui::Key::ArrowRight => {
                                Some(KeyAction::Edit(E::Right(modifiers.shift)))
                            }
                            egui::Key::Enter => Some(KeyAction::Evaluate),
                            egui::Key::Escape
                                if modifiers.shift && self.native_tools.is_spreadsheet_page() =>
                            {
                                Some(KeyAction::Edit(E::Clear))
                            }
                            egui::Key::Escape => Some(KeyAction::Back),
                            egui::Key::Backspace => Some(KeyAction::Edit(E::Backspace)),
                            egui::Key::Delete => Some(KeyAction::Edit(E::Delete)),
                            egui::Key::F9 if self.native_tools.is_spreadsheet_page() => {
                                Some(KeyAction::Tool(keys::Tool::Menu))
                            }
                            egui::Key::C
                                if modifiers.command
                                    && (!copy_event
                                        || !(self.native_tools.is_spreadsheet_page()
                                            || statistics_summary)) =>
                            {
                                Some(KeyAction::Copy)
                            }
                            _ => None,
                        };
                        if self.math_entry.is_some() {
                            if let Some(code) =
                                action.and_then(|_| crate::keymap::egui_key_to_hp(*key))
                            {
                                if modifiers.shift {
                                    self.state.native.shifted = true;
                                }
                                self.route_native_press(KeyPress::code(code), "keyboard", ctx);
                                Some(Vec::new())
                            } else {
                                None
                            }
                        } else {
                            action.and_then(|action| {
                                if self.native_tools.is_function_numeric_page() {
                                    self.native_tools.function_numeric_action(
                                        action,
                                        &self.controller.session_snapshot(),
                                    )
                                } else if self.native_tools.is_geometry_page() {
                                    self.native_tools.geometry_action(action)
                                } else if self.native_tools.is_spreadsheet_page() {
                                    self.native_tools.spreadsheet_action(action)
                                } else if self.native_tools.is_graph_symbolic_page() {
                                    self.native_tools.graph_symbolic_action(action)
                                } else {
                                    self.native_tools.statistics_action(action)
                                }
                            })
                        }
                    }
                    _ => None,
                };
                if let Some(requests) = requests {
                    consumed.push(index);
                    for request in requests {
                        self.handle_native_tool_request(request, ctx);
                    }
                    opened_editor |= self.math_entry.is_some();
                    ctx.request_repaint();
                }
            }
            ctx.input_mut(|input| {
                let mut index = 0;
                input.events.retain(|_| {
                    let keep = !consumed.contains(&index);
                    index += 1;
                    keep
                });
            });
            if opened_editor || !self.native_tools.is_statistics_page() {
                return;
            }
        }
        if self.native_tools.page == Some(crate::ide::native_tools::Page::Settings) {
            let events = ctx.input(|i| i.events.clone());
            let mut consumed = Vec::new();
            for (index, event) in events.iter().enumerate() {
                let requests = match event {
                    egui::Event::Text(text) | egui::Event::Paste(text) => {
                        self.native_tools.home_settings_text(text)
                    }
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } if !modifiers.command && !modifiers.alt => {
                        use crate::ide::native::expression::EditCommand as E;
                        let action = match key {
                            egui::Key::ArrowUp => Some(KeyAction::History(-1)),
                            egui::Key::ArrowDown => Some(KeyAction::History(1)),
                            egui::Key::ArrowLeft | egui::Key::PageUp => {
                                Some(KeyAction::Edit(E::Left(false)))
                            }
                            egui::Key::ArrowRight | egui::Key::PageDown => {
                                Some(KeyAction::Edit(E::Right(false)))
                            }
                            egui::Key::Enter => Some(KeyAction::Evaluate),
                            egui::Key::Escape => Some(KeyAction::Back),
                            egui::Key::Backspace => Some(KeyAction::Edit(E::Backspace)),
                            _ => None,
                        };
                        action.and_then(|action| {
                            self.native_tools.home_settings_action(
                                action,
                                &self.controller.session_snapshot().settings,
                            )
                        })
                    }
                    _ => None,
                };
                if let Some(requests) = requests {
                    consumed.push(index);
                    for request in requests {
                        self.handle_native_tool_request(request, ctx);
                    }
                    ctx.request_repaint();
                }
                if self.native_tools.page != Some(crate::ide::native_tools::Page::Settings) {
                    break;
                }
            }
            ctx.input_mut(|input| {
                let mut index = 0;
                input.events.retain(|_| {
                    let keep = !consumed.contains(&index);
                    index += 1;
                    keep
                });
            });
        }
        // Popup menus need the original events during egui's navigation pass.
        // Reinjecting calculator arrows later prevents menu focus from moving.
        if (matches!(
            self.native_tools.page,
            Some(crate::ide::native_tools::Page::Characters | crate::ide::native_tools::Page::Help)
        ) || self.native_tools.is_picker_page()
            || self.native_tools.graph3d_numeric_navigation_active()
            || self.native_tools.function_plot_setup_open()
            || (self.native_tools.memory.selected_app == crate::ide::native_graph3d::NAME
                && self.native_tools.page == Some(crate::ide::native_tools::Page::Plot)))
            && egui::Popup::is_any_open(ctx)
        {
            return;
        }
        let events = ctx.input(|i| i.events.clone());
        let mut consumed = Vec::new();
        let start_page = self.native_tools.page;
        let mut transitioned = false;
        for (index, event) in events.iter().enumerate() {
            if transitioned {
                if let egui::Event::Key {
                    key,
                    pressed: false,
                    ..
                } = event
                {
                    if let Some(code) = crate::keymap::egui_key_to_hp(*key) {
                        self.state.set_key_down(code, false);
                    }
                }
                if matches!(
                    event,
                    egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::Paste(_)
                ) {
                    consumed.push(index);
                }
                continue;
            }
            if self.native_tools.page == Some(crate::ide::native_tools::Page::Apps)
                && let egui::Event::Text(text) | egui::Event::Paste(text) = event
            {
                self.native_tools.gallery_text(text);
                consumed.push(index);
                ctx.request_repaint();
                continue;
            }
            let egui::Event::Key {
                key,
                pressed,
                repeat,
                modifiers,
                ..
            } = event
            else {
                continue;
            };
            use crate::ide::native_tools::Page;
            let gallery_navigation = self.native_tools.page == Some(Page::Apps)
                && matches!(
                    key,
                    egui::Key::ArrowUp
                        | egui::Key::ArrowDown
                        | egui::Key::ArrowLeft
                        | egui::Key::ArrowRight
                        | egui::Key::Enter
                );
            let catalog_navigation = gallery_navigation
                || matches!(
                    key,
                    egui::Key::ArrowUp | egui::Key::ArrowDown | egui::Key::Enter
                ) && (self.native_tools.picker_owns_navigation(ctx)
                    || self.native_tools.page == Some(Page::Apps)
                    || (ctx.memory(|memory| memory.focused()).is_none()
                        && matches!(
                            self.native_tools.page,
                            Some(
                                Page::Programs
                                    | Page::Notes
                                    | Page::Variables
                                    | Page::CasVariables
                                    | Page::Lists
                                    | Page::Matrices
                                    | Page::Base
                                    | Page::Characters
                                    | Page::Help
                            )
                        )));
            let plot_navigation = matches!(
                self.native_tools.page,
                Some(
                    Page::Apps
                        | Page::Plot
                        | Page::PlotDetail
                        | Page::PlotTable
                        | Page::Base
                        | Page::Characters
                        | Page::Templates
                        | Page::Help
                )
            ) && ctx.memory(|memory| memory.focused()).is_none()
                && matches!(
                    key,
                    egui::Key::ArrowLeft
                        | egui::Key::ArrowRight
                        | egui::Key::ArrowUp
                        | egui::Key::ArrowDown
                        | egui::Key::Plus
                        | egui::Key::Minus
                );
            let graph3d_row_navigation = self.native_tools.graph3d_numeric_navigation_active()
                && matches!(
                    key,
                    egui::Key::ArrowUp
                        | egui::Key::ArrowDown
                        | egui::Key::ArrowLeft
                        | egui::Key::ArrowRight
                );
            let statistics_zoom_navigation = self.native_tools.statistics_zoom_open()
                && matches!(
                    key,
                    egui::Key::ArrowUp
                        | egui::Key::ArrowDown
                        | egui::Key::Enter
                        | egui::Key::Escape
                );
            let statistics_factor_number = self.native_tools.statistics_zoom_factors_open()
                && matches!(
                    key,
                    egui::Key::Num0
                        | egui::Key::Num1
                        | egui::Key::Num2
                        | egui::Key::Num3
                        | egui::Key::Num4
                        | egui::Key::Num5
                        | egui::Key::Num6
                        | egui::Key::Num7
                        | egui::Key::Num8
                        | egui::Key::Num9
                        | egui::Key::Period
                );
            if !catalog_navigation
                && !plot_navigation
                && !graph3d_row_navigation
                && !statistics_zoom_navigation
                && !statistics_factor_number
                && !matches!(
                    key,
                    egui::Key::F1
                        | egui::Key::F2
                        | egui::Key::F3
                        | egui::Key::F4
                        | egui::Key::F6
                        | egui::Key::F7
                        | egui::Key::F8
                        | egui::Key::F9
                        | egui::Key::F10
                        | egui::Key::F11
                        | egui::Key::F12
                        | egui::Key::Escape
                        | egui::Key::PageUp
                        | egui::Key::PageDown
                )
                || modifiers.command
                || modifiers.alt
            {
                continue;
            }
            let Some(code) = crate::keymap::egui_key_to_hp(*key) else {
                continue;
            };
            consumed.push(index);
            self.state.set_key_down(code, *pressed);
            if *pressed
                && (!repeat || catalog_navigation || plot_navigation || graph3d_row_navigation)
            {
                if modifiers.shift {
                    self.state.native.shifted = true;
                }
                self.route_native_press(KeyPress::code(code), "keyboard", ctx);
                transitioned = self.native_tools.page != start_page
                    || self.state.native.pending_tool.is_some()
                    || self.state.native.sleeping;
            }
        }
        ctx.input_mut(|i| {
            i.events = std::mem::take(&mut i.events)
                .into_iter()
                .enumerate()
                .filter(|(index, _)| !consumed.contains(index))
                .map(|(_, event)| event)
                .collect();
        });
    }

    pub(crate) fn route_native_keyboard(&mut self, ctx: &egui::Context) {
        if self.state.firmware_backend {
            return;
        }
        let owner = self.native_input_owner();
        self.state.input_owner = owner;
        if !ctx.input(|i| i.focused) {
            self.keypad.release(&mut self.state);
            self.state.clear_held_keys();
            self.controller.shared.clear_held_keys();
            self.controller.shared.set_touch(None);
            return;
        }
        if owner == InputOwner::Editor {
            return;
        }
        if owner == InputOwner::NativeIdle && self.native_tools.page.is_some() {
            self.route_native_tool_keyboard(ctx);
            return;
        }
        let events = ctx.input(|i| i.events.clone());
        let has_text = events.iter().any(|e| matches!(e, egui::Event::Text(_)));
        let start_epoch = self.controller.shared.input_epoch.load(Ordering::Acquire);
        let start_view = self.state.native.input_epoch;
        let mut consumed = Vec::new();
        let mut transitioned = false;
        let mut suppress_text_events = 0usize;
        // A calculator chord (⌃ on macOS, Alt elsewhere) is never also text:
        // drop the character the chord's own key event produced.
        let mut chord_text = false;
        for (index, event) in events.iter().enumerate() {
            if let egui::Event::Key {
                pressed: true,
                modifiers,
                ..
            } = event
            {
                chord_text = crate::keymap::mod_held(modifiers);
            }
            if transitioned {
                if let egui::Event::Key {
                    key,
                    pressed: false,
                    ..
                } = event
                {
                    if let Some(code) = self
                        .pc_keys
                        .release(*key)
                        .or_else(|| crate::keymap::egui_key_to_hp(*key))
                    {
                        self.state.set_key_down(code, false);
                        self.controller.shared.set_key_down(code, false);
                    }
                }
                if matches!(
                    event,
                    egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::Paste(_)
                ) {
                    consumed.push(index);
                }
                continue;
            }
            let modal = owner == InputOwner::CalculatorModal;
            match event {
                egui::Event::Copy if owner != InputOwner::IdeModal => {
                    if modal {
                        self.controller
                            .shared
                            .push_dialog_event(crate::dialog::DialogEvent::Copy);
                    } else {
                        self.native_clipboard(ctx, false);
                    }
                    consumed.push(index);
                }
                egui::Event::Cut if owner != InputOwner::IdeModal => {
                    if modal {
                        self.controller
                            .shared
                            .push_dialog_event(crate::dialog::DialogEvent::Cut);
                    } else {
                        self.native_clipboard(ctx, true);
                    }
                    consumed.push(index);
                }
                egui::Event::Paste(text) if owner != InputOwner::IdeModal => {
                    if modal {
                        self.controller
                            .shared
                            .push_dialog_event(crate::dialog::DialogEvent::Text(text.clone()));
                    } else if owner == InputOwner::NativeIdle
                        && self.state.native.view == NativeView::Home
                        && self.state.native.history_viewer.is_none()
                    {
                        if text.chars().any(char::is_control) {
                            self.state.status_message="Calculator entry accepts one expression; paste PPL source in the IDE".into();
                        } else {
                            self.state.native.edit(|e| e.type_text(text));
                        }
                    }
                    consumed.push(index);
                    ctx.request_repaint();
                }
                egui::Event::Key {
                    key,
                    pressed,
                    repeat,
                    modifiers,
                    ..
                } => {
                    let chord = crate::keymap::mod_held(modifiers);
                    if *key == egui::Key::F5 && !chord {
                        continue;
                    }
                    if owner == InputOwner::IdeModal && *key != egui::Key::Escape {
                        continue;
                    }
                    let selection = modifiers.shift || self.state.native.shifted;
                    let edit = match key {
                        egui::Key::ArrowLeft => Some(EditCommand::Left(selection)),
                        egui::Key::ArrowRight => Some(EditCommand::Right(selection)),
                        egui::Key::Home => Some(EditCommand::Home(selection)),
                        egui::Key::End => Some(EditCommand::End(selection)),
                        egui::Key::Delete => Some(EditCommand::Delete),
                        egui::Key::A if modifiers.command => Some(EditCommand::SelectAll),
                        egui::Key::Z if modifiers.command => Some(if modifiers.shift {
                            EditCommand::Redo
                        } else {
                            EditCommand::Undo
                        }),
                        egui::Key::Y if modifiers.command => Some(EditCommand::Redo),
                        _ => None,
                    };
                    if modifiers.command {
                        if *pressed {
                            if let Some(edit) = edit {
                                if modal {
                                    self.controller
                                        .shared
                                        .push_dialog_event(crate::dialog::DialogEvent::Edit(edit));
                                } else {
                                    self.native_edit_command(ctx, edit);
                                }
                            } else {
                                match key {
                                    egui::Key::C => {
                                        if modal {
                                            self.controller.shared.push_dialog_event(
                                                crate::dialog::DialogEvent::Copy,
                                            );
                                        } else {
                                            self.native_clipboard(ctx, false);
                                        }
                                    }
                                    egui::Key::X => {
                                        if modal {
                                            self.controller
                                                .shared
                                                .push_dialog_event(crate::dialog::DialogEvent::Cut);
                                        } else {
                                            self.native_clipboard(ctx, true);
                                        }
                                    }
                                    egui::Key::V => {
                                        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste)
                                    }
                                    _ => continue,
                                }
                            }
                        }
                        consumed.push(index);
                        continue;
                    }
                    if let Some(edit) = edit {
                        if *pressed {
                            self.state.native.shifted = false;
                        }
                        if modal
                            || (owner == InputOwner::NativeIdle
                                && self.state.native.view == NativeView::Home)
                        {
                            if *pressed {
                                if modal {
                                    self.controller
                                        .shared
                                        .push_dialog_event(crate::dialog::DialogEvent::Edit(edit));
                                } else {
                                    self.native_edit_command(ctx, edit);
                                }
                            }
                            consumed.push(index);
                            continue;
                        }
                    }
                    let chord_press = if chord && *pressed {
                        crate::keymap::binding_for(*key, *modifiers)
                    } else {
                        None
                    };
                    let released = if *pressed {
                        None
                    } else {
                        self.pc_keys.release(*key)
                    };
                    let Some(mut code) = chord_press
                        .map(|press| press.code)
                        .or(released)
                        .or_else(|| crate::keymap::egui_key_to_hp(*key))
                    else {
                        continue;
                    };
                    if chord_press.is_none() && *key == egui::Key::Tab && modifiers.shift {
                        code = KEY_SHIFT;
                    }
                    if !pressed && *key == egui::Key::Tab {
                        for tab_code in [KEY_SHIFT, KEY_ALPHA] {
                            self.state.set_key_down(tab_code, false);
                            self.controller.shared.set_key_down(tab_code, false);
                        }
                    }
                    if *pressed {
                        if code == KEY_ESC && (*repeat || self.state.keys_down.contains(&code)) {
                            consumed.push(index);
                            continue;
                        }
                        // A held PC key whose binding changed (the chord
                        // modifier went down during key repeat) first lets
                        // go of the calculator key it had pressed.
                        if let Some(previous) = self
                            .pc_keys
                            .release(*key)
                            .filter(|previous| *previous != code)
                        {
                            self.state.set_key_down(previous, false);
                            self.controller.shared.set_key_down(previous, false);
                        }
                        self.pc_keys.press(*key, code);
                        self.state.set_key_down(code, true);
                        if matches!(owner, InputOwner::Program | InputOwner::CalculatorModal) {
                            self.controller.shared.set_key_down(code, true);
                        }
                        let printable = chord_press.is_none()
                            && matches!(
                                key,
                                egui::Key::Num0
                                    | egui::Key::Num1
                                    | egui::Key::Num2
                                    | egui::Key::Num3
                                    | egui::Key::Num4
                                    | egui::Key::Num5
                                    | egui::Key::Num6
                                    | egui::Key::Num7
                                    | egui::Key::Num8
                                    | egui::Key::Num9
                                    | egui::Key::Plus
                                    | egui::Key::Minus
                                    | egui::Key::Slash
                                    | egui::Key::Period
                                    | egui::Key::Comma
                                    | egui::Key::Equals
                                    | egui::Key::Space
                                    | egui::Key::X
                                    | egui::Key::S
                                    | egui::Key::C
                                    | egui::Key::T
                                    | egui::Key::L
                                    | egui::Key::E
                            );
                        let calculator_modifier = self.state.native.shifted
                            || self.state.native.alpha != keys::AlphaMode::Off;
                        if printable && has_text && calculator_modifier {
                            suppress_text_events += 1;
                        }
                        if !printable || !has_text || calculator_modifier {
                            let shift_shortcut = match chord_press {
                                Some(press) => press.with_shift,
                                None => modifiers.shift && *key != egui::Key::Tab && !printable,
                            };
                            if shift_shortcut && owner == InputOwner::NativeIdle {
                                self.state.native.shifted = true;
                            } else if chord_press.is_some_and(|press| press.with_shift) {
                                // A shifted chord presses the calculator's
                                // Shift first for a dialog or a running
                                // program too, as it does for the firmware.
                                // A held chord repeats only its own key.
                                match owner {
                                    InputOwner::CalculatorModal => {
                                        self.state.native.shifted = true;
                                    }
                                    InputOwner::Program if !*repeat => self.route_native_press(
                                        KeyPress::code(KEY_SHIFT),
                                        "keyboard",
                                        ctx,
                                    ),
                                    _ => {}
                                }
                            }
                            self.route_native_press(KeyPress::code(code), "keyboard", ctx);
                        }
                    } else {
                        self.state.set_key_down(code, false);
                        self.controller.shared.set_key_down(code, false);
                    }
                    consumed.push(index);
                }
                egui::Event::Text(_) if std::mem::take(&mut chord_text) => consumed.push(index),
                egui::Event::Text(text) if owner != InputOwner::IdeModal => {
                    if suppress_text_events > 0 {
                        suppress_text_events -= 1;
                        consumed.push(index);
                        continue;
                    }
                    if modal {
                        self.controller
                            .shared
                            .push_dialog_event(crate::dialog::DialogEvent::Text(text.clone()));
                    } else {
                        for ch in text.chars() {
                            let mut bytes = [0; 4];
                            let mapped = crate::keymap::map_char(ch.encode_utf8(&mut bytes));
                            self.route_native_press(
                                KeyPress {
                                    code: if mapped == Some(KEY_ENTER) {
                                        None
                                    } else {
                                        mapped
                                    },
                                    ch: Some(ch),
                                },
                                "keyboard",
                                ctx,
                            );
                        }
                    }
                    consumed.push(index);
                }
                _ => {}
            }
            transitioned = self.controller.shared.input_epoch.load(Ordering::Acquire)
                != start_epoch
                || self.state.native.input_epoch != start_view;
        }
        ctx.input_mut(|i| {
            i.events = std::mem::take(&mut i.events)
                .into_iter()
                .enumerate()
                .filter(|(i, _)| !consumed.contains(i))
                .map(|(_, e)| e)
                .collect()
        });
    }

    pub(crate) fn submit_native_home(&mut self, ctx: &egui::Context) {
        if self.finish_math_entry(true, ctx) {
            return;
        }
        // A new evaluation never starts under an earlier error box.
        self.state.native.message_box = None;
        let expression = match self
            .state
            .native
            .displayed_editor()
            .evaluation_text(self.state.native.cas_mode)
        {
            Ok(source) => source.trim().to_string(),
            Err(error) => {
                self.state.native.error = Some(error.clone());
                self.state.native.last_outcome = Some(
                    serde_json::json!({"status":"error","error":error,"result":null,"typed_result":null}),
                );
                self.state.native.caller = NativeCaller::Home;
                // The G1 reports a Home error in a message box over Home.
                self.state.native.message_box =
                    Some(crate::ide::native::chrome::home_error_text(&error));
                self.state.native.touch_view();
                self.state.status_message = error;
                ctx.request_repaint();
                return;
            }
        };
        if self.state.native.cas_mode {
            let display = self.state.native.home_input.clone();
            let request = if display == expression {
                crate::ide::native_tools::Request::Cas(expression)
            } else {
                crate::ide::native_tools::Request::CasDisplay {
                    source: expression,
                    display,
                }
            };
            self.handle_native_tool_request(request, ctx);
            return;
        }
        if self.controller.running() || self.native_compile.is_some() {
            return;
        }
        if expression.is_empty() {
            return;
        }
        self.refresh_native_sources();
        let catalog = std::sync::Arc::new(self.native_catalog.sources.clone());
        self.release_native_input();
        self.running = None;
        self.state.native.begin(
            NativeOperation::Home {
                expression: self.state.native.home_input.clone(),
            },
            NativeCaller::Home,
        );
        if matches!(
            self.controller
                .evaluate_home_with_catalog(&expression, None, Some(catalog)),
            crate::ide::execution::RunStart::Started
        ) {
            self.state.vm_state = crate::ide::VmExecutionState::Running;
            self.state.native.edit(|e| e.set_text(""));
            self.focus_native_calculator(ctx);
            ctx.request_repaint();
        }
    }

    pub(super) fn complete_native_operation(
        &mut self,
        value: Option<String>,
        error: Option<String>,
    ) {
        let snapshot = self.controller.session_snapshot();
        let typed = if error.is_none() {
            snapshot
                .last_value
                .as_ref()
                .map(|value| crate::ide::native::portable_display_json(value, &snapshot.settings))
        } else {
            None
        };
        let operation = self.state.native.operation.take();
        let home_evaluation = matches!(operation, Some(NativeOperation::Home { .. }));
        let home_expression = match &operation {
            Some(NativeOperation::Home { expression }) => Some(expression.clone()),
            Some(NativeOperation::Program {
                home_expression, ..
            }) => home_expression.clone(),
            None => None,
        };
        self.state.native.outcome_handled = true;
        self.state.native.error = error.clone();
        if let Some(expression) = home_expression.clone()
            && home_evaluation
            && let Some(error) = &error
        {
            // The G1 reports a Home error in a message box over Home: no
            // history entry, and the entry line keeps what was typed.
            self.state.native.caller = NativeCaller::Home;
            self.state.native.edit(|e| e.set_text(&expression));
            self.state.native.message_box =
                Some(crate::ide::native::chrome::home_error_text(error));
            self.state.native.set_view(NativeView::Home);
            self.state.vm_state = crate::ide::VmExecutionState::Idle;
        } else if let Some(expression) = home_expression {
            self.state.native.add_history(
                expression.clone(),
                error.clone().or(value.clone()).unwrap_or_default(),
                error.is_some(),
                if error.is_none() { typed.clone() } else { None },
            );
            if error.is_none()
                && let Some(value) = snapshot.last_value.as_ref()
            {
                let display = value
                    .to_value()
                    .string_form(snapshot.settings.home_format());
                if let Some(entry) = self.state.native.history.back_mut()
                    && display != entry.result
                {
                    entry.home_display = Some(crate::ide::native::HistoryDisplay {
                        source: entry.result.clone(),
                        text: display,
                    });
                }
            }
            self.state.native.caller = NativeCaller::Home;
            if error.is_none() {
                self.state.native.edit(|e| e.set_text(""));
                if home_evaluation
                    && !self
                        .controller
                        .shared
                        .output_requested
                        .load(Ordering::Acquire)
                {
                    self.state.native.set_view(NativeView::Home);
                    self.state.vm_state = crate::ide::VmExecutionState::Idle;
                    self.state.status_message = "Native Home".into();
                } else {
                    self.state.native.set_view(NativeView::ProgramOutput);
                }
            } else {
                self.state.native.edit(|e| e.set_text(&expression));
                self.state.native.set_view(NativeView::Error);
            }
        } else if error.is_some() {
            self.state.native.set_view(NativeView::Error);
        } else {
            self.state.native.set_view(NativeView::ProgramOutput);
        }
        self.release_native_input();
        self.state.native.touch_view();
        self.state.native.last_outcome = Some(
            serde_json::json!({"status":if error.is_some(){"error"}else{"success"},"result":value,"error":error,"typed_result":typed}),
        );
        self.state.native.record(serde_json::json!({"origin":"worker","action":"operation_complete","result":value,"error":error,"typed_result":typed,"operation":format!("{operation:?}"),"input_epoch":self.controller.shared.input_epoch.load(Ordering::Acquire)}));
        self.trace_native_checkpoint("operation_complete");
    }

    pub(super) fn finish_native_stop(&mut self, outcome: Option<WorkerOutcome>) {
        match &outcome {
            Some(WorkerOutcome::Success {
                value_str,
                steps,
                elapsed,
            }) => {
                if self.state.native.operation.is_some() {
                    self.console.print_diagnostic(format!(
                        "--- Program finished: returned {value_str} ({steps} steps) ---"
                    ));
                }
                self.state.vm_state = crate::ide::VmExecutionState::Terminated;
                self.state.step_count = *steps;
                self.state.elapsed_time = *elapsed;
                self.complete_native_operation(Some(value_str.clone()), None);
                self.state.status_message = "Program finished".into();
                return;
            }
            Some(WorkerOutcome::Error(error)) if error.kind != ppl_vm::ErrorKind::Interrupted => {
                self.console.print_error(error.to_string());
                self.state.vm_state = crate::ide::VmExecutionState::Error(error.to_string());
                self.complete_native_operation(None, Some(error.to_string()));
                self.state.status_message = "Runtime error".into();
                return;
            }
            _ => {}
        }
        let operation = self.state.native.operation.take();
        if operation.is_some() {
            self.console
                .print_diagnostic("--- Execution interrupted ---");
            self.state.native.last_outcome = Some(
                serde_json::json!({"status":if outcome.is_some(){"interrupted"}else{"stopped_without_outcome"},"worker_outcome":format!("{outcome:?}"),"operation":format!("{operation:?}"),"session_generation":self.controller.session_snapshot().generation}),
            );
        }
        self.state.native.outcome_handled = true;
        self.state.native.set_view(self.state.native.caller.view());
        self.restore_native_catalog_program_after_stop();
        self.release_native_input();
        self.state.vm_state = crate::ide::VmExecutionState::Idle;
        self.native_vm_state = crate::ide::VmExecutionState::Idle;
        self.state.status_message = "Stopped".into();
    }

    pub(crate) fn run_native_selected(&mut self, ctx: &egui::Context) {
        if self.controller.running() || self.native_compile.is_some() {
            return;
        }
        self.refresh_native_catalog();
        let Some(entry) = self
            .state
            .native
            .catalog
            .get(self.state.native.selected)
            .cloned()
        else {
            return;
        };
        let Some(index) = self.catalog_editor_index(&entry) else {
            return;
        };
        self.editor.active_tab_index = index;
        self.editor.tabs[index].run_entry = Some(entry.name.clone());
        self.state.native.set_view(NativeView::Catalog);
        if entry.params > 0 {
            self.open_run_config();
        } else {
            self.editor.tabs[index].run_args.clear();
            self.run_source(false, false, ctx);
        }
    }
}

#[cfg(test)]
mod remediation_tests {
    use super::*;

    fn home() -> (IdeDesktopApp, egui::Context) {
        let mut app = IdeDesktopApp::default();
        app.state.native.view = NativeView::Home;
        app.state.calc_input_focus = true;
        (app, egui::Context::default())
    }
    fn press(app: &mut IdeDesktopApp, ctx: &egui::Context, code: i64) {
        app.route_native_press(KeyPress::code(code), "virtual", ctx);
    }
    fn wait(app: &mut IdeDesktopApp, predicate: impl Fn(&IdeDesktopApp) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            app.poll_execution();
            if predicate(app) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timeout: {:?}",
                app.state.vm_state
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    #[test]
    fn shifted_functions_space_ans_alpha_and_lock_use_central_actions() {
        let (mut app, ctx) = home();
        for code in [KEY_SHIFT, KEY_SIN] {
            press(&mut app, &ctx, code);
        }
        assert_eq!(app.state.native.home_input, "ASIN()");
        assert_eq!(app.state.native.editor.cursor(), 5);
        app.state.native.edit(|e| e.set_text(""));
        press(&mut app, &ctx, KEY_ANS);
        assert_eq!(app.state.native.home_input, " ");
        for code in [KEY_SHIFT, KEY_PLUS] {
            press(&mut app, &ctx, code);
        }
        assert_eq!(app.state.native.home_input, " Ans");
        app.state.native.edit(|e| e.set_text(""));
        for code in [
            KEY_ALPHA,
            KEY_VARS,
            KEY_ALPHA,
            KEY_ALPHA,
            KEY_TOOLBOX,
            KEY_TEMPLATE,
            KEY_ALPHA,
        ] {
            press(&mut app, &ctx, code);
        }
        assert_eq!(app.state.native.home_input, "ABC");
        assert_eq!(app.state.native.alpha, keys::AlphaMode::Off);
        for code in [KEY_SHIFT, KEY_ALPHA, KEY_VARS] {
            press(&mut app, &ctx, code);
        }
        assert_eq!(app.state.native.home_input, "ABCa");
    }
    #[test]
    fn structured_fraction_from_keypad_evaluates_and_can_be_edited() {
        let (mut app, ctx) = home();
        for code in [KEY_1, KEY_ABC, KEY_2, KEY_RIGHT, KEY_ENTER] {
            press(&mut app, &ctx, code);
        }
        wait(&mut app, |a| !a.controller.worker_alive());
        assert_eq!(app.state.native.history.back().unwrap().result, "0.5");
        press(&mut app, &ctx, KEY_UP);
        press(&mut app, &ctx, KEY_UP);
        assert_eq!(app.state.native.home_input, "");
        assert_eq!(app.state.native.history_text(), Some("(1)/(2)"));
        press(&mut app, &ctx, KEY_ENTER);
        assert_eq!(app.state.native.home_input, "(1)/(2)");
        app.state.native.edit(|e| {
            e.apply(EditCommand::Home(false));
            e.apply(EditCommand::Right(false));
            e.apply(EditCommand::Delete);
            e.insert("3");
        });
        assert_eq!(app.state.native.home_input, "(3)/(2)");
        press(&mut app, &ctx, KEY_ENTER);
        wait(&mut app, |a| !a.controller.worker_alive());
        assert_eq!(app.state.native.history.back().unwrap().result, "1.5");
    }
    #[test]
    fn history_browses_all_entries_and_restores_unsent_draft() {
        let (mut app, ctx) = home();
        for i in 0..10 {
            app.state
                .native
                .add_history(format!("{i}+1"), format!("{}", i + 1), false, None);
        }
        app.state.native.edit(|e| e.set_text("draft"));
        for _ in 0..12 {
            press(&mut app, &ctx, KEY_UP);
        }
        assert_eq!(app.state.native.home_input, "draft");
        press(&mut app, &ctx, KEY_SHIFT);
        press(&mut app, &ctx, KEY_UP);
        assert_eq!(app.state.native.history_text(), Some("0+1"));
        assert_eq!(app.state.native.history_first_visible(), 0);
        for _ in 0..20 {
            press(&mut app, &ctx, KEY_DOWN);
        }
        assert_eq!(app.state.native.home_input, "draft");
        assert_eq!(app.state.native.history_position, None);
        assert_eq!(app.state.native.history.len(), 10);
    }
    #[test]
    fn clipboard_paste_cursor_selection_undo_and_delete_go_to_home() {
        let (mut app, ctx) = home();
        app.state.native.edit(|e| e.set_text("12"));
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let _ = ctx.run(
            egui::RawInput {
                events: vec![
                    key(egui::Key::ArrowLeft, egui::Modifiers::NONE),
                    egui::Event::Paste("3".into()),
                ],
                ..Default::default()
            },
            |ctx| app.route_native_keyboard(ctx),
        );
        assert_eq!(app.state.native.home_input, "132");
        let _ = ctx.run(
            egui::RawInput {
                events: vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
                ..Default::default()
            },
            |ctx| app.route_native_keyboard(ctx),
        );
        assert_eq!(app.state.native.home_input, "12");
        let _ = ctx.run(
            egui::RawInput {
                events: vec![
                    key(egui::Key::A, egui::Modifiers::COMMAND),
                    egui::Event::Paste("π".into()),
                    key(egui::Key::Home, egui::Modifiers::NONE),
                    key(egui::Key::Delete, egui::Modifiers::NONE),
                ],
                ..Default::default()
            },
            |ctx| app.route_native_keyboard(ctx),
        );
        assert_eq!(app.state.native.home_input, "");
    }
    /// The calculator chord modifier of this platform.
    fn chord() -> egui::Modifiers {
        if cfg!(target_os = "macos") {
            egui::Modifiers::CTRL
        } else {
            egui::Modifiers::ALT
        }
    }
    fn pc_key(
        key: egui::Key,
        pressed: bool,
        repeat: bool,
        modifiers: egui::Modifiers,
    ) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat,
            modifiers,
        }
    }
    fn keyboard(app: &mut IdeDesktopApp, ctx: &egui::Context, events: Vec<egui::Event>) {
        let _ = ctx.run(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ctx| app.route_native_keyboard(ctx),
        );
    }
    #[test]
    fn a_held_pc_key_whose_binding_changes_lets_go_of_its_first_calculator_key() {
        let (mut app, ctx) = home();
        let plain = egui_key_to_hp(egui::Key::S).unwrap();
        let chorded = binding_for(egui::Key::S, chord()).unwrap().code;
        assert_ne!(plain, chorded);
        keyboard(
            &mut app,
            &ctx,
            vec![pc_key(egui::Key::S, true, false, egui::Modifiers::NONE)],
        );
        assert!(app.state.keys_down.contains(&plain));
        // The chord modifier goes down while S is held: its repeat is now
        // another calculator key.
        keyboard(
            &mut app,
            &ctx,
            vec![pc_key(egui::Key::S, true, true, chord())],
        );
        assert!(!app.state.keys_down.contains(&plain));
        assert!(!app.controller.shared.is_key_down(plain));
        assert!(app.state.keys_down.contains(&chorded));
        keyboard(
            &mut app,
            &ctx,
            vec![pc_key(egui::Key::S, false, false, chord())],
        );
        assert!(app.state.keys_down.is_empty());
    }
    #[test]
    fn a_shifted_chord_presses_shift_for_a_running_program_and_a_dialog() {
        let (mut app, ctx) = home();
        let shifted = chord() | egui::Modifiers::SHIFT;
        assert_eq!(
            binding_for(egui::Key::I, shifted),
            Some(CalcPress {
                code: KEY_SIN,
                with_shift: true
            })
        );
        // A running program reads Shift as a key of its own, once; a held
        // chord repeats only the key.
        app.state.vm_state = crate::ide::VmExecutionState::Running;
        keyboard(
            &mut app,
            &ctx,
            vec![
                pc_key(egui::Key::I, true, false, shifted),
                pc_key(egui::Key::I, true, true, shifted),
            ],
        );
        let queued: Vec<_> = app
            .controller
            .shared
            .key_queue
            .lock()
            .unwrap()
            .drain(..)
            .map(|press| press.code)
            .collect();
        assert_eq!(queued, [Some(KEY_SHIFT), Some(KEY_SIN), Some(KEY_SIN)]);
        keyboard(
            &mut app,
            &ctx,
            vec![pc_key(egui::Key::I, false, false, shifted)],
        );
        // A calculator dialog gets the key's shifted function.
        app.state.vm_state = crate::ide::VmExecutionState::Idle;
        *app.controller.shared.active_dialog.lock().unwrap() =
            Some(ppl_vm::host::Dialog::Message { text: "x".into() });
        keyboard(
            &mut app,
            &ctx,
            vec![pc_key(egui::Key::I, true, false, shifted)],
        );
        let Some(KeyAction::Template(function)) = keys::resolve_key(KEY_SIN, true) else {
            panic!("Shift SIN is a function template");
        };
        assert_ne!(
            keys::resolve_key(KEY_SIN, false),
            keys::resolve_key(KEY_SIN, true)
        );
        let events = app.controller.shared.take_dialog_events();
        assert!(
            matches!(events.as_slice(), [crate::dialog::DialogEvent::Template(template)] if *template == function),
            "{events:?}"
        );
        assert!(!app.state.native.shifted);
    }
    #[test]
    fn on_interrupts_loop_and_subsequent_run_succeeds() {
        let (mut app, ctx) = home();
        app.editor.active_tab_mut().unwrap().content =
            "EXPORT LOOP() BEGIN REPEAT WAIT(0.01); UNTIL 0; END;".into();
        app.handle_action(IdeAction::RunProgram, &ctx);
        wait(&mut app, |a| a.controller.worker_alive());
        press(&mut app, &ctx, KEY_ON);
        wait(&mut app, |a| {
            !a.controller.worker_alive() && !a.native_stopping
        });
        assert_eq!(app.state.vm_state, crate::ide::VmExecutionState::Idle);
        app.editor.active_tab_mut().unwrap().content = "EXPORT NEXT() BEGIN RETURN 7; END;".into();
        app.handle_action(IdeAction::RunProgram, &ctx);
        wait(&mut app, |a| {
            a.state.vm_state == crate::ide::VmExecutionState::Terminated
        });
        assert!(
            matches!(app.controller.outcome(),Some(WorkerOutcome::Success{value_str,..}) if value_str=="7")
        );
    }
    #[test]
    fn off_on_preserves_expression_and_ignores_asleep_typing() {
        let (mut app, ctx) = home();
        app.state.native.edit(|e| e.set_text("123"));
        press(&mut app, &ctx, KEY_SHIFT);
        press(&mut app, &ctx, KEY_ON);
        assert!(app.state.native.sleeping);
        press(&mut app, &ctx, KEY_4);
        assert_eq!(app.state.native.home_input, "123");
        press(&mut app, &ctx, KEY_ON);
        assert!(!app.state.native.sleeping);
        assert_eq!(app.state.native.home_input, "123");
    }
    #[test]
    fn fraction_key_cycles_typed_answer_without_replacing_value_or_expression() {
        let (mut app, ctx) = home();
        app.state.native.add_history(
            "5.25".into(),
            "5.25".into(),
            false,
            Some(serde_json::json!({"type":"real","value":"5.25"})),
        );
        for expected in ["21/4", "5+1/4", "5.25"] {
            press(&mut app, &ctx, KEY_ABC);
            let entry = app.state.native.history.back().unwrap();
            assert_eq!(entry.result, expected);
            assert_eq!(entry.expression, "5.25");
            assert_eq!(entry.typed_result.as_ref().unwrap()["value"], "5.25");
            assert!(app.state.native.home_input.is_empty());
        }
        app.state.native.edit(|e| e.insert("2"));
        press(&mut app, &ctx, KEY_ABC);
        assert_eq!(app.state.native.home_input, "(2)/()");
    }
    #[test]
    fn active_app_variable_tracks_home_cas_and_math_entry_context() {
        let (mut app, ctx) = home();
        use crate::ide::native_apps::{GraphApp, GraphKind};
        for (name, kind, expected) in [
            ("Function", GraphKind::Function, "X"),
            ("Parametric", GraphKind::Parametric, "T"),
            ("Polar", GraphKind::Polar, "θ"),
            ("Sequence", GraphKind::Sequence, "N"),
        ] {
            app.native_tools.memory.selected_app = name.into();
            app.native_tools
                .memory
                .graphs
                .insert(name.into(), GraphApp::new(kind));
            app.state.native.edit(|e| e.set_text(""));
            press(&mut app, &ctx, KEY_XTN);
            assert_eq!(app.state.native.home_input, expected);
        }
        app.state.native.cas_mode = true;
        app.state.native.edit(|e| e.set_text(""));
        press(&mut app, &ctx, KEY_XTN);
        assert_eq!(app.state.native.home_input, "x");
    }
    #[test]
    fn desktop_tool_shortcuts_navigate_without_consuming_field_text() {
        let (mut app, ctx) = home();
        app.state.native.edit(|e| e.set_text("home draft"));
        app.native_tools
            .open(crate::ide::native_tools::Page::Programs);
        let _ = ctx.run(
            egui::RawInput {
                events: vec![
                    egui::Event::Text("37".into()),
                    egui::Event::Key {
                        key: egui::Key::F2,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::SHIFT,
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                app.route_native_keyboard(ctx);
                assert_eq!(
                    ctx.input(|i| i.events.clone()),
                    vec![egui::Event::Text("37".into())]
                );
            },
        );
        assert_eq!(
            app.state.native.pending_tool,
            Some(keys::Tool::SymbolicSetup)
        );
        assert_eq!(app.state.native.home_input, "home draft");
    }
    #[test]
    fn virtual_tool_selection_and_history_do_not_edit_hidden_home() {
        let (mut app, ctx) = home();
        app.state.native.edit(|e| e.set_text("123"));
        app.native_tools
            .open(crate::ide::native_tools::Page::Programs);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            press(&mut app, ctx, KEY_SHIFT);
            press(&mut app, ctx, KEY_LEFT);
            assert!(ctx.input(|i| i.events.iter().any(|event| matches!(event, egui::Event::Key {key:egui::Key::ArrowLeft, modifiers, ..} if modifiers.shift))));
            press(&mut app, ctx, KEY_UP);
            press(&mut app, ctx, KEY_ENTER);
        });
        assert_eq!(app.state.native.home_input, "123");
        assert!(!app.controller.worker_alive());
        app.native_tools.open(crate::ide::native_tools::Page::Apps);
        app.native_tools.memory.selected_app = "Function".into();
        let before = app.native_tools.memory.selected_app.clone();
        press(&mut app, &ctx, KEY_DOWN);
        assert_eq!(app.native_tools.memory.selected_app, before);
        assert_eq!(app.native_tools.memory.gallery.highlight, "Statistics 1Var");
        press(&mut app, &ctx, KEY_ENTER);
        assert_eq!(
            app.native_tools.page,
            Some(crate::ide::native_tools::Page::Numeric)
        );
        assert_eq!(app.native_tools.memory.selected_app, "Statistics 1Var");
    }
    #[test]
    fn library_prefix_and_arrows_leave_home_and_active_app_unchanged_until_start() {
        use crate::ide::native_tools::Page;
        let (mut app, ctx) = home();
        app.state.native.edit(|e| e.set_text("12+"));
        app.native_tools.open(Page::Apps);
        press(&mut app, &ctx, KEY_RIGHT);
        assert_eq!(
            app.native_tools.memory.gallery.highlight,
            "Advanced Graphing"
        );
        assert_eq!(app.controller.session_snapshot().active_app, "Function");
        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Text("sp".into())],
                ..Default::default()
            },
            |ctx| app.route_native_keyboard(ctx),
        );
        assert_eq!(app.native_tools.memory.gallery.highlight, "Spreadsheet");
        assert_eq!(app.state.native.home_input, "12+");
        assert_eq!(app.controller.session_snapshot().active_app, "Function");
        press(&mut app, &ctx, KEY_ENTER);
        assert_eq!(app.native_tools.page, Some(Page::Numeric));
        assert_eq!(app.controller.session_snapshot().active_app, "Spreadsheet");
        assert_eq!(app.native_tools.memory.gallery.recent, ["Spreadsheet"]);
        assert_eq!(app.state.native.home_input, "12+");
    }
    #[test]
    fn library_coalesced_navigation_enter_and_later_text_follow_event_order() {
        use crate::ide::native_tools::Page;
        let (mut app, ctx) = home();
        app.state.native.edit(|e| e.set_text("12+"));
        app.native_tools.open(Page::Apps);
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = ctx.run(
            egui::RawInput {
                events: vec![
                    key(egui::Key::ArrowRight),
                    key(egui::Key::Enter),
                    egui::Event::Text("sp".into()),
                ],
                ..Default::default()
            },
            |ctx| app.route_native_keyboard(ctx),
        );
        assert_eq!(
            app.controller.session_snapshot().active_app,
            "Advanced Graphing"
        );
        assert_eq!(app.native_tools.page, Some(Page::Symbolic));
        assert_eq!(app.state.native.home_input, "12+");
    }
    #[test]
    fn function_inline_editor_keeps_invalid_drafts_and_preserves_hidden_home() {
        use crate::ide::native_tools::{MathTarget, Page, Request};
        let (mut app, ctx) = home();
        app.state.native.edit(|e| e.set_text("12+"));
        app.native_tools.open(Page::Symbolic);
        app.handle_native_tool_request(
            Request::EditMath(MathTarget::Curve {
                app: "Function".into(),
                index: 0,
                second: false,
                clear: false,
            }),
            &ctx,
        );
        assert_eq!(app.native_tools.page, Some(Page::Symbolic));
        press(&mut app, &ctx, KEY_SIN);
        assert_eq!(app.state.native.home_input, "SIN()");
        assert_eq!(app.state.native.editor.cursor(), 4);
        press(&mut app, &ctx, KEY_DEL);
        assert_eq!(app.state.native.home_input, "");
        app.state.native.edit(|e| e.set_text("X+()"));
        press(&mut app, &ctx, KEY_ENTER);
        assert!(app.math_entry.is_some());
        assert!(app.native_tools.error.is_some());
        press(&mut app, &ctx, KEY_ESC);
        assert!(app.math_entry.is_none());
        assert_eq!(app.state.native.home_input, "12+");
        assert!(
            app.native_tools.memory.graphs["Function"].curves[0]
                .expression
                .is_empty()
        );
        assert_eq!(app.native_tools.page, Some(Page::Symbolic));
    }
    #[test]
    fn spreadsheet_menu_keeps_the_current_formula_draft_and_caret() {
        use crate::ide::native_tools::Page;
        let (mut app, ctx) = home();
        app.native_tools.memory.selected_app = "Spreadsheet".into();
        app.native_tools.open(Page::Numeric);
        press(&mut app, &ctx, KEY_ENTER);
        app.state.native.edit(|editor| {
            editor.set_text("=(A1:A2)");
            editor.set_cursor(1, false);
        });

        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::F9,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| app.route_native_keyboard(ctx),
        );
        assert!(app.native_tools.spreadsheet_tool_picker_open());
        press(&mut app, &ctx, KEY_ESC);
        assert!(!app.native_tools.spreadsheet_tool_picker_open());
        assert_eq!(app.state.native.home_input, "=(A1:A2)");
        assert_eq!(app.state.native.editor.cursor(), 1);

        press(&mut app, &ctx, KEY_MENU);
        for _ in 0..3 {
            press(&mut app, &ctx, KEY_DOWN);
        }
        press(&mut app, &ctx, KEY_ENTER);
        assert!(app.spreadsheet_cell_math_entry());
        assert_eq!(app.state.native.home_input, "=AVERAGE(A1:A2)");
        assert_eq!(app.state.native.editor.cursor(), 8);
        assert!(app.native_tools.memory.models.spreadsheet.cells.is_empty());
    }

    #[test]
    fn function_numeric_shared_editor_validates_async_keeps_invalid_drafts_and_fences_cancel() {
        use crate::ide::native_tools::Page;
        let (mut app, ctx) = home();
        app.state.layout = crate::ide::layout::WorkspaceLayout::Calculator;
        app.display.last_display_rect =
            egui::Rect::from_min_size(egui::pos2(40., 40.), egui::vec2(640., 480.));
        app.state.native.edit(|e| e.set_text("12+"));
        app.native_tools.open(Page::NumericSetup);
        fn frame(app: &mut IdeDesktopApp, ctx: &egui::Context) {
            let _ = ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280., 900.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    app.poll_execution();
                    app.consume_native_tool(ctx);
                    app.poll_native_tools(ctx);
                    app.render_native_tools(ctx);
                },
            );
        }
        fn settle(app: &mut IdeDesktopApp, ctx: &egui::Context) {
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                frame(app, ctx);
                if !app.native_tools.calculating() {
                    return;
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        press(&mut app, &ctx, KEY_ENTER);
        app.state.native.edit(|e| e.set_text("2*3"));
        press(&mut app, &ctx, KEY_ENTER);
        assert!(app.math_entry.is_some());
        settle(&mut app, &ctx);
        assert!(app.math_entry.is_none());
        assert_eq!(app.state.native.home_input, "12+");
        assert_eq!(
            app.controller
                .session_snapshot()
                .app_numeric_settings()
                .start,
            ppl_math::Real::from_i64(6)
        );
        assert_eq!(
            app.controller
                .session_snapshot()
                .app_numeric_settings()
                .start
                .to_string(),
            "6"
        );
        press(&mut app, &ctx, KEY_DOWN);
        press(&mut app, &ctx, KEY_ENTER);
        app.state.native.edit(|e| e.set_text("0"));
        press(&mut app, &ctx, KEY_ENTER);
        settle(&mut app, &ctx);
        assert!(app.math_entry.is_some());
        assert_eq!(app.state.native.home_input, "0");
        assert!(
            app.native_tools
                .error
                .as_deref()
                .unwrap()
                .contains("positive")
        );
        assert_eq!(
            app.controller
                .session_snapshot()
                .app_numeric_settings()
                .step,
            ppl_math::Real::parse("0.1").unwrap()
        );
        app.state.native.edit(|e| e.set_text("0.25"));
        press(&mut app, &ctx, KEY_ENTER);
        settle(&mut app, &ctx);
        assert!(app.math_entry.is_none());
        assert_eq!(app.state.native.home_input, "12+");
        assert_eq!(
            app.controller
                .session_snapshot()
                .app_numeric_settings()
                .step
                .to_string(),
            "0.25"
        );
        press(&mut app, &ctx, KEY_NUM);
        settle(&mut app, &ctx);
        assert_eq!(app.native_tools.numeric_table()[1][0], Some(6.25));
        press(&mut app, &ctx, KEY_SHIFT);
        press(&mut app, &ctx, KEY_NUM);
        frame(&mut app, &ctx);
        press(&mut app, &ctx, KEY_UP);
        press(&mut app, &ctx, KEY_ENTER);
        app.state.native.edit(|e| e.set_text("30"));
        press(&mut app, &ctx, KEY_ENTER);
        app.controller
            .mutate_memory(|memory| {
                memory
                    .set_variable(
                        "A",
                        ppl_vm::PortableValue::Real(ppl_math::Real::from_i64(7)),
                    )
                    .map_err(|e| e.to_string())
            })
            .unwrap();
        settle(&mut app, &ctx);
        assert!(app.math_entry.is_some());
        assert_eq!(
            app.controller
                .session_snapshot()
                .app_numeric_settings()
                .start,
            ppl_math::Real::from_i64(6)
        );
        assert!(
            app.native_tools
                .error
                .as_deref()
                .unwrap()
                .contains("changed during calculation")
        );
        press(&mut app, &ctx, KEY_ESC);
        assert!(app.math_entry.is_none());
        assert_eq!(app.state.native.home_input, "12+");
        press(&mut app, &ctx, KEY_ENTER);
        app.state.native.edit(|e| e.set_text("10"));
        press(&mut app, &ctx, KEY_ENTER);
        press(&mut app, &ctx, KEY_ESC);
        frame(&mut app, &ctx);
        assert!(app.math_entry.is_none());
        assert_eq!(
            app.controller
                .session_snapshot()
                .app_numeric_settings()
                .start,
            ppl_math::Real::from_i64(6)
        );
        assert_eq!(app.state.native.home_input, "12+");
    }
    #[test]
    fn function_setup_routes_real_overrides_and_restores_defaults_without_home_edits() {
        use crate::ide::native_tools::Page;
        let (mut app, ctx) = home();
        app.state.native.edit(|e| e.set_text("12+"));
        let before = format!("{:?}", app.controller.session_snapshot().settings);
        app.native_tools.open(Page::SymbolicSetup);
        press(&mut app, &ctx, KEY_ENTER);
        press(&mut app, &ctx, KEY_DOWN);
        press(&mut app, &ctx, KEY_DOWN);
        press(&mut app, &ctx, KEY_ENTER);
        press(&mut app, &ctx, KEY_DOWN);
        press(&mut app, &ctx, KEY_ENTER);
        for _ in 0..6 {
            press(&mut app, &ctx, KEY_DOWN);
        }
        press(&mut app, &ctx, KEY_ENTER);
        press(&mut app, &ctx, KEY_RIGHT);
        press(&mut app, &ctx, KEY_ENTER);
        for _ in 0..7 {
            press(&mut app, &ctx, KEY_DOWN);
        }
        press(&mut app, &ctx, KEY_ENTER);
        press(&mut app, &ctx, KEY_DOWN);
        press(&mut app, &ctx, KEY_ENTER);
        press(&mut app, &ctx, KEY_DOWN);
        press(&mut app, &ctx, KEY_ENTER);
        let snapshot = app.controller.session_snapshot();
        let a = &snapshot.app_settings["Function"];
        assert_eq!((a.angle, a.format, a.digits, a.complex), (2, 6, 11, 1));
        assert_eq!(format!("{:?}", snapshot.settings), before);
        assert_eq!(app.state.native.home_input, "12+");
        press(&mut app, &ctx, KEY_DEL);
        assert_eq!(
            app.controller.session_snapshot().app_settings["Function"].complex,
            0
        );
        press(&mut app, &ctx, KEY_SHIFT);
        press(&mut app, &ctx, KEY_ESC);
        assert_eq!(
            app.controller.session_snapshot().app_settings["Function"],
            ppl_vm::AppSettings::default()
        );
        assert_eq!(app.state.native.home_input, "12+");
    }
    #[test]
    fn library_start_cannot_replace_a_busy_session_or_close_the_gallery() {
        use crate::ide::native_tools::{Page, Request};
        let (mut app, ctx) = home();
        app.native_tools.open(Page::Apps);
        let owner = app.controller.reserve_native_operation().unwrap();
        app.handle_native_tool_request(Request::StartApp("Spreadsheet".into()), &ctx);
        assert_eq!(app.native_tools.page, Some(Page::Apps));
        assert_eq!(app.controller.session_snapshot().active_app, "Function");
        assert!(app.native_tools.error.is_some());
        assert!(app.native_tools.memory.gallery.recent.is_empty());
        drop(owner);
    }
    #[test]
    fn settings_numeric_draft_commits_once_and_does_not_reach_home() {
        let (mut app, ctx) = home();
        app.state.native.edit(|e| e.set_text("7+"));
        app.native_tools
            .open(crate::ide::native_tools::Page::Settings);
        for _ in 0..5 {
            press(&mut app, &ctx, KEY_DOWN);
        }
        assert_eq!(
            app.native_tools
                .home_settings_snapshot(&app.controller.session_snapshot().settings)["focus"],
            "Bits"
        );
        let type_text = |app: &mut IdeDesktopApp, text: &str| {
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![egui::Event::Text(text.into())],
                    ..Default::default()
                },
                |ctx| app.route_native_keyboard(ctx),
            );
        };
        type_text(&mut app, "128");
        press(&mut app, &ctx, KEY_ENTER);
        assert_eq!(app.controller.session_snapshot().settings.int_bits, 32);
        assert!(
            !app.native_tools
                .home_settings_snapshot(&app.controller.session_snapshot().settings)["error"]
                .is_null()
        );
        press(&mut app, &ctx, KEY_ESC);
        type_text(&mut app, "64");
        press(&mut app, &ctx, KEY_ENTER);
        press(&mut app, &ctx, KEY_DOWN);
        press(&mut app, &ctx, KEY_ENTER);
        let settings = app.controller.session_snapshot().settings;
        assert_eq!(settings.int_bits, 64);
        assert!(!settings.int_signed);
        assert!(!app.native_tools.home_settings_snapshot(&settings)["error"].is_null());
        press(&mut app, &ctx, KEY_UP);
        type_text(&mut app, "63");
        press(&mut app, &ctx, KEY_ENTER);
        press(&mut app, &ctx, KEY_DOWN);
        press(&mut app, &ctx, KEY_ENTER);
        let settings = app.controller.session_snapshot().settings;
        assert_eq!(settings.int_bits, 63);
        assert!(settings.int_signed);
        press(&mut app, &ctx, KEY_UP);
        type_text(&mut app, "64");
        press(&mut app, &ctx, KEY_ENTER);
        let settings = app.controller.session_snapshot().settings;
        assert_eq!(settings.int_bits, 63);
        assert!(settings.int_signed);
        assert!(!app.native_tools.home_settings_snapshot(&settings)["error"].is_null());
        assert_eq!(app.state.native.home_input, "7+");
        assert!(!app.controller.worker_alive());
    }
    #[test]
    fn desktop_shift_tab_function_shortcut_consumes_matching_text_once() {
        let (mut app, ctx) = home();
        let event = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let _ = ctx.run(
            egui::RawInput {
                events: vec![event(egui::Key::Tab, egui::Modifiers::SHIFT)],
                ..Default::default()
            },
            |ctx| app.route_native_keyboard(ctx),
        );
        assert!(app.state.native.shifted);
        let _ = ctx.run(
            egui::RawInput {
                events: vec![
                    event(egui::Key::S, egui::Modifiers::NONE),
                    egui::Event::Text("s".into()),
                ],
                ..Default::default()
            },
            |ctx| app.route_native_keyboard(ctx),
        );
        assert_eq!(app.state.native.home_input, "ASIN()");
        assert!(!app.state.native.shifted);
    }
    #[test]
    fn hexagesimal_key_enters_evaluates_and_toggles_documented_value() {
        let (mut app, ctx) = home();
        for code in [
            KEY_1, KEY_SHIFT, KEY_ABC, KEY_2, KEY_2, KEY_SHIFT, KEY_ABC, KEY_3, KEY_0, KEY_SHIFT,
            KEY_ABC,
        ] {
            press(&mut app, &ctx, code);
        }
        assert_eq!(app.state.native.home_input, "1°22′30″");
        press(&mut app, &ctx, KEY_ENTER);
        wait(&mut app, |app| !app.controller.worker_alive());
        assert_eq!(app.state.native.history.back().unwrap().result, "1°22′30″");
        press(&mut app, &ctx, KEY_SHIFT);
        press(&mut app, &ctx, KEY_ABC);
        assert_eq!(app.state.native.history.back().unwrap().result, "1.375");
        press(&mut app, &ctx, KEY_SHIFT);
        press(&mut app, &ctx, KEY_ABC);
        assert_eq!(app.state.native.history.back().unwrap().result, "1°22′30″");
    }

    #[test]
    fn polar_key_enters_complex_value_and_toggles_existing_answer() {
        let (mut app, ctx) = home();
        app.controller
            .mutate_memory(|memory| {
                memory.settings.angle = ppl_vm::AngleMode::Degrees;
                Ok(())
            })
            .unwrap();
        for code in [KEY_2, KEY_SHIFT, KEY_TIMES, KEY_9, KEY_0, KEY_ENTER] {
            press(&mut app, &ctx, code);
        }
        wait(&mut app, |app| !app.controller.worker_alive());
        assert_eq!(app.state.native.history.back().unwrap().result, "2∡90");
        press(&mut app, &ctx, KEY_SHIFT);
        press(&mut app, &ctx, KEY_TIMES);
        assert_eq!(app.state.native.history.back().unwrap().result, "2*i");
        press(&mut app, &ctx, KEY_SHIFT);
        press(&mut app, &ctx, KEY_TIMES);
        assert_eq!(app.state.native.history.back().unwrap().result, "2∡90");
    }
    #[test]
    fn desktop_catalog_arrows_repeat_and_enter_match_virtual_dispatch() {
        use crate::ide::native_tools::Page;
        for page in [
            Page::Apps,
            Page::Notes,
            Page::Programs,
            Page::Variables,
            Page::Lists,
            Page::Matrices,
        ] {
            let (mut app, ctx) = home();
            app.native_tools.open(page);
            app.native_tools.memory.name = "A_ITEM".into();
            app.controller
                .mutate_memory(|memory| {
                    memory
                        .store_note("A_ITEM", "first".into())
                        .map_err(|e| e.to_string())?;
                    memory
                        .store_note("B_ITEM", "second".into())
                        .map_err(|e| e.to_string())?;
                    memory
                        .store_program("A_ITEM", "EXPORT AA() BEGIN RETURN 1; END;".into())
                        .map_err(|e| e.to_string())?;
                    memory
                        .store_program("B_ITEM", "EXPORT BB() BEGIN RETURN 2; END;".into())
                        .map_err(|e| e.to_string())?;
                    for name in ["A_ITEM", "B_ITEM"] {
                        let value = match page {
                            Page::Lists => {
                                ppl_vm::PortableValue::List(vec![ppl_vm::PortableValue::Real(
                                    ppl_math::Real::ONE,
                                )])
                            }
                            Page::Matrices => ppl_vm::PortableValue::Matrix {
                                rows: 1,
                                cols: 1,
                                vector: false,
                                data: vec![ppl_vm::PortableValue::Real(ppl_math::Real::ONE)],
                            },
                            _ => ppl_vm::PortableValue::Real(ppl_math::Real::ONE),
                        };
                        memory
                            .set_variable(name, value)
                            .map_err(|e| e.to_string())?;
                    }
                    Ok(())
                })
                .unwrap();
            let event = |key, repeat| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![event(egui::Key::ArrowDown, true)],
                    ..Default::default()
                },
                |ctx| app.route_native_keyboard(ctx),
            );
            let selected = if page == Page::Apps {
                app.native_tools.memory.gallery.highlight.clone()
            } else {
                app.native_tools.memory.name.clone()
            };
            press(&mut app, &ctx, KEY_UP);
            press(&mut app, &ctx, KEY_DOWN);
            assert_eq!(
                if page == Page::Apps {
                    &app.native_tools.memory.gallery.highlight
                } else {
                    &app.native_tools.memory.name
                },
                &selected,
                "{page:?}"
            );
            if page == Page::Apps {
                assert_ne!(selected, "Function");
            } else if page != Page::Variables {
                assert_eq!(selected, "B_ITEM", "{page:?}");
            }
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![event(egui::Key::Enter, false)],
                    ..Default::default()
                },
                |ctx| app.route_native_keyboard(ctx),
            );
            if page == Page::Apps {
                assert_eq!(selected, "Statistics 1Var");
                assert_eq!(app.native_tools.page, Some(Page::Numeric));
            } else if matches!(page, Page::Variables | Page::Lists | Page::Matrices) {
                assert!(app.math_entry.is_some(), "{page:?}");
            } else {
                assert_eq!(
                    ctx.memory(|m| m.focused()),
                    Some(egui::Id::new("native_catalog_content"))
                );
            }
        }
    }
    #[test]
    fn scientific_keypad_products_and_nth_root_evaluate_real_inputs() {
        for (codes, expected) in [
            (
                vec![KEY_SHIFT, KEY_POW, KEY_3, KEY_RIGHT, KEY_8, KEY_ENTER],
                2.0,
            ),
            (vec![KEY_2, KEY_SIN, KEY_3, KEY_0, KEY_ENTER], 1.0),
            (
                vec![KEY_1, KEY_4, KEY_SHIFT, KEY_SQR, KEY_8, KEY_ENTER],
                14.0 * 8.0_f64.sqrt(),
            ),
        ] {
            let (mut app, ctx) = home();
            app.controller
                .mutate_memory(|memory| {
                    memory.settings.angle = ppl_vm::AngleMode::Degrees;
                    Ok(())
                })
                .unwrap();
            for code in codes {
                press(&mut app, &ctx, code);
            }
            wait(&mut app, |app| !app.controller.worker_alive());
            let entry = app.state.native.history.back().unwrap();
            assert!(!entry.error, "{entry:?}");
            let actual = entry.typed_result.as_ref().unwrap()["value"]
                .as_str()
                .unwrap()
                .parse::<f64>()
                .unwrap();
            assert!((actual - expected).abs() < 1e-9, "{entry:?}");
        }
    }
    #[test]
    fn home_nested_open_program_calls_use_one_worker_and_preserve_ide_selection() {
        let (mut app, ctx) = home();
        app.editor
            .new_tab("DOUBLE.hpprgm", "EXPORT DOUBLE(x) BEGIN RETURN 2*x; END;");
        let active = app.editor.active_tab().unwrap().id;
        app.state
            .native
            .edit(|editor| editor.set_text("2+DOUBLE(DOUBLE(1))"));
        app.submit_native_home(&ctx);
        assert!(matches!(
            app.state.native.operation,
            Some(NativeOperation::Home { .. })
        ));
        wait(&mut app, |app| !app.controller.worker_alive());
        assert_eq!(app.state.native.history.back().unwrap().result, "6");
        assert_eq!(app.editor.active_tab().unwrap().id, active);
        assert_eq!(
            app.controller.session_snapshot().globals["Ans"],
            ppl_vm::PortableValue::Real(ppl_math::Real::from_i64(6))
        );
        assert!(app.native_compile.is_none());
    }
    #[test]
    fn home_nested_installed_calls_survive_tab_close_without_reinitializing() {
        let (mut app, ctx) = home();
        let source =
            "LOCAL count:=10; EXPORT COUNTER(x) BEGIN count:=count+1; RETURN count+x; END;";
        app.controller
            .mutate_memory(|memory| {
                memory
                    .store_program("Saved", source.into())
                    .map_err(|error| error.to_string())
            })
            .unwrap();
        app.editor.new_tab("Saved.hpprgm", source);
        let tab = app.editor.tabs.len() - 1;
        for (expression, expected) in [("COUNTER(COUNTER(0))", "23"), ("COUNTER(0)", "13")] {
            app.state.native.edit(|editor| editor.set_text(expression));
            app.submit_native_home(&ctx);
            wait(&mut app, |app| !app.controller.worker_alive());
            let entry = app.state.native.history.back().unwrap();
            assert!(!entry.error, "{entry:?}");
            assert_eq!(entry.result, expected);
            if expected == "23" {
                app.editor.close_tab(tab);
            }
        }
        assert_eq!(app.state.native.history.len(), 2);
        assert_eq!(
            app.editor.tabs.len(),
            1,
            "Home must not reopen a stored program tab"
        );
    }
    #[test]
    fn home_nested_program_input_uses_actual_dialog_and_continues_expression() {
        let (mut app, ctx) = home();
        app.editor.new_tab("Input.hpprgm","EXPORT DOUBLE(x) BEGIN RETURN 2*x; END; EXPORT ASKVALUE() BEGIN LOCAL v:=0; IF INPUT(v) THEN RETURN v; END; RETURN -1; END;");
        app.state
            .native
            .edit(|editor| editor.set_text("2+DOUBLE(ASKVALUE())"));
        app.submit_native_home(&ctx);
        wait(&mut app, |app| {
            app.controller
                .shared
                .active_dialog
                .lock()
                .unwrap()
                .is_some()
        });
        press(&mut app, &ctx, KEY_2);
        press(&mut app, &ctx, KEY_ENTER);
        wait(&mut app, |app| !app.controller.worker_alive());
        assert_eq!(app.state.native.history.back().unwrap().result, "6");
        assert!(
            app.controller
                .shared
                .active_dialog
                .lock()
                .unwrap()
                .is_none()
        );
    }
    #[test]
    fn on_interrupts_nested_home_call_and_next_home_expression_succeeds() {
        let (mut app, ctx) = home();
        app.editor.new_tab(
            "Loop.hpprgm",
            "EXPORT SPIN(x) BEGIN WHILE 1 DO x:=x+1; END; RETURN x; END;",
        );
        app.state
            .native
            .edit(|editor| editor.set_text("2+SPIN(SPIN(0))"));
        app.submit_native_home(&ctx);
        wait(&mut app, |app| app.controller.worker_alive());
        press(&mut app, &ctx, KEY_ON);
        wait(&mut app, |app| {
            !app.controller.worker_alive() && !app.native_stopping
        });
        app.state.native.edit(|editor| editor.set_text("2+3"));
        app.submit_native_home(&ctx);
        wait(&mut app, |app| !app.controller.worker_alive());
        assert_eq!(app.state.native.history.back().unwrap().result, "5");
    }
    #[test]
    fn home_retains_requested_output_without_reopening_old_output_on_math() {
        let (mut app, ctx) = home();
        app.editor.new_tab("Output.hpprgm",r#"EXPORT SAY() BEGIN PRINT("Visible"); RETURN 7; END; EXPORT PAINT() BEGIN RECT_P(0,0,319,239,#00FF00h); RETURN 8; END; EXPORT ASK() BEGIN LOCAL x:=0; INPUT(x); RETURN x; END;"#);
        for expression in ["SAY()", "PAINT()"] {
            app.state.native.edit(|editor| editor.set_text(expression));
            app.submit_native_home(&ctx);
            wait(&mut app, |app| !app.controller.worker_alive());
            assert_eq!(
                app.state.native.view,
                NativeView::ProgramOutput,
                "{expression}"
            );
            press(&mut app, &ctx, KEY_ESC);
            assert_eq!(app.state.native.view, NativeView::Home);
            app.state.native.edit(|editor| editor.set_text("2+3"));
            app.submit_native_home(&ctx);
            wait(&mut app, |app| !app.controller.worker_alive());
            assert_eq!(app.state.native.view, NativeView::Home);
            assert_eq!(app.state.native.history.back().unwrap().result, "5");
        }
        app.state.native.edit(|editor| editor.set_text("ASK()"));
        app.submit_native_home(&ctx);
        wait(&mut app, |app| {
            app.controller
                .shared
                .active_dialog
                .lock()
                .unwrap()
                .is_some()
        });
        press(&mut app, &ctx, KEY_2);
        press(&mut app, &ctx, KEY_ENTER);
        wait(&mut app, |app| !app.controller.worker_alive());
        assert_eq!(
            app.state.native.view,
            NativeView::Home,
            "a temporary INPUT dialog is not retained output"
        );
    }
}
