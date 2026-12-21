//! The calculator in a window of its own (`ppl calc`, or Detach in the IDE),
//! and the IDE as a second window of `ppl calc`.
use super::*;
use crate::ide::{
    calc_window::{self, ZOOMS},
    calculator, skin,
};
use egui::{Pos2, Rect, Vec2};

impl IdeDesktopApp {
    /// The calculator shows in a window of its own, not in the IDE dock.
    pub(crate) fn calculator_windowed(&self) -> bool {
        self.presentation == Presentation::Calculator || self.state.calc_window.detached
    }

    /// `ppl gui` with the calculator detached: its window, beside the IDE.
    pub(super) fn show_calculator_viewport(&mut self, ctx: &egui::Context) {
        let monitor = ctx.input(|i| i.viewport().monitor_size);
        let zoom = calc_window::fitted_zoom(self.state.calc_window.zoom, monitor);
        let mut builder = calc_window::builder(self.state.calc_window.on_top, zoom);
        if self.calc_window_open_at.is_none() {
            self.calc_window_open_at =
                calc_window::restore_position(self.state.calc_window.position, monitor);
        }
        if let Some(position) = self.calc_window_open_at {
            builder = builder.with_position(position);
        }
        ctx.show_viewport_immediate(calc_window::viewport_id(), builder, |ctx, class| {
            if class == egui::ViewportClass::Embedded {
                // This platform cannot open a second window: dock it again.
                self.state.calc_window.detached = false;
                return;
            }
            self.calculator_window(ctx);
        });
    }

    /// `ppl calc` with the IDE open: the IDE in a second window.
    pub(super) fn show_ide_viewport(&mut self, ctx: &egui::Context) {
        let builder = egui::ViewportBuilder::default()
            .with_title("HP Prime PPL Emulator & Native IDE")
            .with_inner_size([1200.0, 820.0])
            .with_min_inner_size([800.0, 500.0]);
        ctx.show_viewport_immediate(calc_window::ide_viewport_id(), builder, |ctx, class| {
            if class == egui::ViewportClass::Embedded {
                self.ide_window_open = false;
                return;
            }
            self.menu_bar.handle_shortcuts(ctx, &mut self.state);
            self.ide_panels(ctx);
            self.ide_overlays(ctx);
            if ctx.input(|i| i.viewport().close_requested()) {
                self.ide_window_open = false;
            }
        });
    }

    /// Everything the calculator does in the window that shows it.
    pub(super) fn calculator_window(&mut self, ctx: &egui::Context) {
        let (focused, monitor, outer, close) = ctx.input(|i| {
            let v = i.viewport();
            (i.focused, v.monitor_size, v.outer_rect, v.close_requested())
        });
        let root = self.presentation == Presentation::Calculator;
        if !root
            && let Some(image) = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Screenshot {
                        image, user_data, ..
                    } if user_data.data.is_none() => Some(image.clone()),
                    _ => None,
                })
            })
        {
            self.calc_window_screenshot = Some(image);
        }
        if close && !root {
            // Closing the detached window docks the calculator again.
            self.dock_calculator();
        }
        if let Some(r) = outer.filter(|r| r.is_finite()) {
            self.state.calc_window.position = Some([r.min.x, r.min.y]);
        }
        if root {
            // The root window's size and level follow the preferences.
            let zoom = calc_window::fitted_zoom(self.state.calc_window.zoom, monitor);
            let size = calc_window::window_size(zoom);
            if !self.calc_window_position_checked
                && let (Some(m), Some(r)) = (monitor, outer.filter(|r| r.is_finite()))
            {
                // The saved position was applied before any monitor was
                // known. If it is clearly off every screen (its display is
                // gone), bring the window back; not every window manager does.
                self.calc_window_position_checked = true;
                if calc_window::restore_position(Some([r.min.x, r.min.y]), Some(m)).is_none() {
                    let centred = ((m - size) / 2.0).max(Vec2::ZERO).to_pos2();
                    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(centred));
                }
            }
            if self.calc_window_size_sent != Some(size) {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
                self.calc_window_size_sent = Some(size);
            }
            let on_top = self.state.calc_window.on_top;
            if self.calc_window_on_top_sent != Some(on_top) {
                ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(if on_top {
                    egui::WindowLevel::AlwaysOnTop
                } else {
                    egui::WindowLevel::Normal
                }));
                self.calc_window_on_top_sent = Some(on_top);
            }
        }

        // The window's own focus is the calculator's keyboard focus.
        self.state.calc_input_focus = focused;
        self.state.input_owner = self.native_input_owner();
        self.calculator_window_shortcuts(ctx, monitor);
        if self.state.firmware_backend {
            self.forward_calc_keys(ctx);
        } else {
            self.route_native_keyboard(ctx);
        }
        self.update_display_texture(ctx);
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| self.calculator_body(ui, monitor));
        self.calculator_lcd_frame(ctx);
        self.flush_virtual_keys(ctx);
    }

    /// The LCD's interaction, in the window that shows it: Native tool pages
    /// over the LCD, pointer and dialog taps, composed LCD captures and
    /// firmware touch. Runs after the LCD has been laid out this frame.
    pub(super) fn calculator_lcd_frame(&mut self, ctx: &egui::Context) {
        self.consume_native_tool(ctx);
        if self.native_tools.page.is_none() {
            self.route_native_pointer(ctx);
        }
        self.render_native_tools(ctx);
        self.poll_composed_lcd(ctx);
        let dialog_open = self
            .controller
            .shared
            .active_dialog
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some();
        if dialog_open && ctx.input(|i| i.pointer.primary_pressed()) {
            if let Some(touch) = ctx
                .input(|i| i.pointer.interact_pos())
                .and_then(|pos| self.display.project_pointer_pos(pos))
            {
                self.controller
                    .shared
                    .push_dialog_event(crate::dialog::DialogEvent::Pointer {
                        x: touch.x,
                        y: touch.y,
                    });
            }
        }
        self.forward_touch(ctx);
    }

    fn calculator_window_shortcuts(&mut self, ctx: &egui::Context, monitor: Option<Vec2>) {
        let command = egui::Modifiers::COMMAND;
        let consume = |key| ctx.input_mut(|i| i.consume_key(command, key));
        if consume(egui::Key::W) {
            self.close_calculator_window(ctx);
        }
        let zoom = self.state.calc_window.zoom;
        if consume(egui::Key::Equals) || consume(egui::Key::Plus) {
            if let Some(z) = calc_window::step_zoom(zoom, true, monitor) {
                self.state.calc_window.zoom = z;
            }
        }
        if consume(egui::Key::Minus) {
            if let Some(z) = calc_window::step_zoom(zoom, false, monitor) {
                self.state.calc_window.zoom = z;
            }
        }
        if consume(egui::Key::Num0) {
            self.state.calc_window.zoom = 1.0;
        }
        if consume(egui::Key::I) {
            self.state.queue_action(match self.presentation {
                Presentation::Calculator => IdeAction::ToggleIdeWindow,
                Presentation::Ide => IdeAction::DetachCalculator(false),
            });
        }
    }

    /// The drawn calculator filling its window, plus the window controls.
    fn calculator_body(&mut self, ui: &mut egui::Ui, monitor: Option<Vec2>) {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let f = calc_window::device_frame(ui.max_rect(), ppp);
        let body = f.rect(
            0.0,
            0.0,
            calculator::DEVICE_SIZE.x,
            calculator::DEVICE_SIZE.y,
        );
        // Underneath everything: the housing's right-click menu.
        let housing = ui.interact(body, ui.id().with("calc-window-body"), egui::Sense::click());
        let painter = ui.painter().clone();
        let fonts = skin::LegendFonts::of(&ctx);
        skin::housing::paint(&painter, f, &self.state.skin, &fonts, true);
        let lcd = Rect::from_min_size(
            f.at(skin::LCD_ORIGIN.x, skin::LCD_ORIGIN.y),
            skin::LCD_SIZE * f.scale,
        );
        self.display.paint_at(ui, &mut self.state, lcd);
        skin::lcd::paint_glass(&painter, lcd, self.state.skin.lcd_look, ppp);
        self.keypad.paint_at(ui, &mut self.state, f.origin, f.scale);

        // Menu and close, shown while the pointer is over the calculator.
        let hovering = ctx.input(|i| i.pointer.hover_pos().is_some_and(|p| body.contains(p)));
        let shown =
            ctx.animate_bool_with_time(ui.id().with("calc-window-controls"), hovering, 0.15);
        let radius = calc_window::BUTTON_RADIUS * f.scale;
        let button = |ui: &mut egui::Ui, at: Pos2, name: &str| {
            let rect = Rect::from_center_size(f.at(at.x, at.y), Vec2::splat(2.0 * radius));
            ui.interact(rect, ui.id().with(name), egui::Sense::click())
        };
        let menu = button(ui, calc_window::MENU_BUTTON, "calc-window-menu");
        let close = button(ui, calc_window::CLOSE_BUTTON, "calc-window-close");
        let controls = [menu.rect, close.rect];
        if shown > 0.0 {
            paint_window_button(&painter, menu.rect, menu.hovered(), shown, false);
            paint_window_button(&painter, close.rect, close.hovered(), shown, true);
        }
        let close_tip = match self.presentation {
            Presentation::Calculator => "Quit",
            Presentation::Ide => "Return the calculator to the IDE",
        };
        if close.on_hover_text(close_tip).clicked() {
            self.close_calculator_window(&ctx);
        }
        egui::Popup::menu(&menu).show(|ui| self.calculator_window_menu(ui, monitor));

        // What the host has to say goes on the housing above the glass,
        // never on the LCD. A click dismisses a fall-back notice.
        let mut notice_rect = None;
        if let Some((text, color, dismissible)) = calculator::session_notice(&self.state) {
            let rect = f.rect(
                calc_window::NOTICE[0],
                calc_window::NOTICE[1],
                calc_window::NOTICE[2],
                calc_window::NOTICE[3],
            );
            notice_rect = Some(rect);
            painter.rect_filled(rect, 4.0 * f.scale, egui::Color32::from_black_alpha(215));
            let font = egui::FontId::proportional((9.5 * f.scale).clamp(8.0, 16.0));
            let galley = painter.layout(text.clone(), font, color, rect.width() - 8.0 * f.scale);
            let clipped = painter.with_clip_rect(rect);
            clipped.galley(
                Pos2::new(
                    rect.left() + 4.0 * f.scale,
                    rect.center().y - galley.size().y.min(rect.height()) / 2.0,
                ),
                galley,
                color,
            );
            let response = ui
                .interact(
                    rect,
                    ui.id().with("calc-window-notice"),
                    egui::Sense::click(),
                )
                .on_hover_text(if dismissible {
                    format!("{text}\n\nClick to dismiss.")
                } else {
                    text
                });
            if dismissible && response.clicked() {
                self.state.queue_action(IdeAction::DismissEngineNotice);
            }
        }

        // Dragging bare housing moves the window.
        let pressed_at = ctx.input(|i| {
            i.pointer
                .primary_pressed()
                .then(|| i.pointer.interact_pos())
                .flatten()
        });
        if let Some(pos) = pressed_at
            && calc_window::is_housing(pos, f)
            && !controls.iter().any(|r| r.contains(pos))
            && !notice_rect.is_some_and(|r| r.contains(pos))
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        egui::Popup::context_menu(&housing).show(|ui| self.calculator_window_menu(ui, monitor));
    }

    fn calculator_window_menu(&mut self, ui: &mut egui::Ui, monitor: Option<Vec2>) {
        let ctx = ui.ctx().clone();
        let shortcut = |keys: &str| crate::ide::menu::keys(&ctx, keys);
        ui.menu_button("Zoom", |ui| {
            for (zoom, label) in ZOOMS {
                let selected = (self.state.calc_window.zoom - zoom).abs() < 1e-3;
                let fits = calc_window::preset_fits(zoom, monitor);
                if ui
                    .add_enabled(fits, egui::Button::selectable(selected, label))
                    .on_disabled_hover_text("Larger than this display")
                    .clicked()
                {
                    self.state
                        .queue_action(IdeAction::SetCalculatorZoom((zoom * 100.0).round() as u16));
                    ui.close();
                }
            }
            ui.separator();
            ui.label(
                egui::RichText::new(format!(
                    "{} larger · {} smaller · {} 100%",
                    shortcut("Ctrl+="),
                    shortcut("Ctrl+-"),
                    shortcut("Ctrl+0")
                ))
                .small()
                .color(theme::TEXT_MUTED),
            );
        });
        ui.checkbox(&mut self.state.calc_window.on_top, "Always on top");
        ui.menu_button("Appearance", |ui| {
            calculator::appearance_menu(ui, &mut self.state);
        });
        ui.separator();
        ui.menu_button("Engine", |ui| {
            for choice in crate::ide::EngineChoice::ALL {
                if ui
                    .radio(self.state.engine_choice == choice, choice.label())
                    .clicked()
                {
                    self.state.queue_action(IdeAction::ChooseEngine(choice));
                    ui.close();
                }
            }
        });
        if self.state.firmware_backend {
            for (enabled, title, action) in calculator::session_actions(&self.state) {
                if ui.add_enabled(enabled, egui::Button::new(title)).clicked() {
                    self.state.queue_action(action);
                    ui.close();
                }
            }
        } else {
            for (label, action) in [
                ("Home", IdeAction::NativeHome),
                ("Programs", IdeAction::NativeCatalog),
            ] {
                if ui.button(label).clicked() {
                    self.state.queue_action(action);
                    ui.close();
                }
            }
        }
        ui.separator();
        if ui.button("Save LCD screenshot…").clicked() {
            self.state.queue_action(IdeAction::TakeScreenshot);
            ui.close();
        }
        let (label, action) = match self.presentation {
            Presentation::Calculator if self.ide_window_open => {
                ("Hide IDE", IdeAction::ToggleIdeWindow)
            }
            Presentation::Calculator => ("Open IDE", IdeAction::ToggleIdeWindow),
            Presentation::Ide => ("Return to IDE", IdeAction::DetachCalculator(false)),
        };
        if ui
            .add(egui::Button::new(label).shortcut_text(shortcut("Ctrl+I")))
            .clicked()
        {
            self.state.queue_action(action);
            ui.close();
        }
        if self.presentation == Presentation::Calculator
            && ui
                .add(egui::Button::new("Quit").shortcut_text(shortcut("Ctrl+W")))
                .clicked()
        {
            self.close_calculator_window(ui.ctx());
            ui.close();
        }
    }

    /// ⌘W / close button: quit `ppl calc`, or dock a detached calculator.
    fn close_calculator_window(&mut self, ctx: &egui::Context) {
        match self.presentation {
            Presentation::Calculator => {
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
            }
            Presentation::Ide => self.dock_calculator(),
        }
    }

    /// The calculator goes back into the IDE dock.
    pub(super) fn dock_calculator(&mut self) {
        if self.presentation != Presentation::Ide {
            return;
        }
        self.state.calc_window.detached = false;
        self.state.show_calculator = true;
        self.calc_window_open_at = None;
        self.state.calc_input_focus = false;
        self.keypad.release(&mut self.state);
        self.display.last_display_rect = egui::Rect::NOTHING;
    }

    /// The calculator leaves the dock for its own window.
    pub(super) fn detach_calculator(&mut self) {
        if self.presentation != Presentation::Ide || self.state.calc_window.detached {
            return;
        }
        self.keypad.release(&mut self.state);
        self.display.last_display_rect = egui::Rect::NOTHING;
        self.state.calc_input_focus = false;
        self.state.calc_window.detached = true;
        self.calc_window_open_at = None;
    }

    /// Menu bar, toolbar, status bar and the workspace.
    pub(super) fn ide_panels(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("menu_bar")
            .exact_height(24.0)
            .show(ctx, |ui| {
                self.menu_bar.render(ui, &mut self.state);
            });
        egui::TopBottomPanel::top("toolbar")
            .exact_height(40.0)
            .show(ctx, |ui| {
                self.toolbar.render(ui, &mut self.state);
            });
        if self.state.show_status_bar {
            egui::TopBottomPanel::bottom("status_bar")
                .exact_height(22.0)
                .show(ctx, |ui| {
                    self.status_bar.render(ui, &mut self.state);
                });
        }
        self.render_workspace(ctx);
    }

    /// Program manager and dialogs: drawn in the IDE's window.
    pub(super) fn ide_overlays(&mut self, ctx: &egui::Context) {
        let active_source = self
            .editor
            .active_tab()
            .map(|tab| (tab.title.as_str(), tab.content.as_str()));
        self.program_manager.show(ctx, active_source);
        self.dialogs.render(ctx, &mut self.state, &mut self.editor);
        if self.dialogs.diagnostics.open {
            let info = self.debug_info();
            self.dialogs.diagnostics.show(ctx, info);
        }
    }

    /// What Help → Diagnostics shows.
    pub(crate) fn debug_info(&self) -> crate::ide::debug_info::DebugInfo {
        let state = &self.state;
        let engine = if state.firmware_backend {
            "G1 Firmware"
        } else {
            "Native PPL"
        };
        let mut facts = vec![
            (
                "engine",
                format!("{engine} (choice: {})", state.engine_choice.label()),
            ),
            (
                "firmware session",
                state.firmware_session.label().to_owned(),
            ),
            ("presentation", format!("{:?}", self.presentation)),
        ];
        if let Some(notice) = &state.engine_notice {
            facts.push(("engine notice", notice.clone()));
        }
        if let Some(automation) = &self.automation {
            facts.push((
                "automation",
                format!("step {} of {}", automation.next, automation.steps.len()),
            ));
        }
        let app_state = std::env::var_os("PPL_APP_STATE_DIR")
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from)
            .or_else(|| {
                eframe::storage_dir(match self.presentation {
                    Presentation::Calculator => "HP Prime Calculator",
                    Presentation::Ide => "HP Prime PPL Emulator & Native IDE",
                })
            })
            .map(|dir| dir.join("app.ron"));
        let firmware_profile = self.firmware.as_ref().and_then(|f| f.profile());
        let session_log = firmware_profile.as_ref().map(|p| p.join("session.log"));
        let trace = &state.native.trace;
        let native_trace = trace
            .iter()
            .skip(trace.len().saturating_sub(50))
            .map(|record| {
                let line = record.to_string();
                if line.chars().count() > 300 {
                    line.chars().take(300).collect::<String>() + "…"
                } else {
                    line
                }
            })
            .collect();
        crate::ide::debug_info::DebugInfo {
            paths: vec![
                (
                    "log file",
                    ppl_diag::report::current_log_file().map(std::path::Path::to_path_buf),
                ),
                ("crash reports", ppl_diag::paths::crashes_dir()),
                ("window state (app.ron)", app_state),
                ("layout", super::default_layout_config_path()),
                (
                    "Native calculator",
                    crate::ide::native_profile::default_directory(),
                ),
                ("firmware calculator", firmware_profile),
                ("firmware session.log", session_log),
            ],
            facts,
            firmware_error: self.firmware_error.clone(),
            native_trace,
            firmware_overrides: state.firmware.overrides(),
        }
    }
}

/// A round window control: a "···" menu or a close cross.
fn paint_window_button(
    painter: &egui::Painter,
    rect: Rect,
    hovered: bool,
    opacity: f32,
    close: bool,
) {
    use egui::{Color32, Stroke};
    let fill = match (close, hovered) {
        (true, true) => Color32::from_rgb(232, 72, 64),
        (false, true) => Color32::from_rgb(92, 96, 104),
        _ => Color32::from_rgb(58, 61, 67),
    };
    let c = rect.center();
    let r = rect.width() / 2.0;
    painter.circle_filled(c, r, fill.gamma_multiply(opacity));
    painter.circle_stroke(
        c,
        r,
        Stroke::new(r * 0.12, Color32::from_black_alpha((160.0 * opacity) as u8)),
    );
    let ink = Color32::from_gray(235).gamma_multiply(opacity);
    if close {
        let d = r * 0.38;
        let s = Stroke::new(r * 0.2, ink);
        painter.line_segment([c + Vec2::new(-d, -d), c + Vec2::new(d, d)], s);
        painter.line_segment([c + Vec2::new(-d, d), c + Vec2::new(d, -d)], s);
    } else {
        for dx in [-0.42, 0.0, 0.42] {
            painter.circle_filled(c + Vec2::new(dx * r, 0.0), r * 0.13, ink);
        }
    }
}
