//! Proportional HP Prime G1 keys, with press/release pointer capture.
mod definitions;
use super::{IdeAppState, skin};
pub use definitions::KEYS;
use egui::{Pos2, Rect, Sense, Vec2};

#[derive(Debug, Clone, Copy)]
pub struct KeyDef {
    pub label: &'static str,
    pub code: i64,
    pub device_code: u16,
    pub secondary: &'static str,
    pub alpha: &'static str,
    /// Absolute coordinates in the 381×797 reference device.
    pub bounds: [f32; 4],
}
impl KeyDef {
    pub fn rect(&self, origin: Pos2, scale: f32) -> Rect {
        Rect::from_min_max(
            origin + Vec2::new(self.bounds[0], self.bounds[1]) * scale,
            origin + Vec2::new(self.bounds[2], self.bounds[3]) * scale,
        )
    }
    pub fn directional(&self) -> bool {
        matches!(self.code, 2 | 7 | 8 | 12)
    }
}

#[derive(Debug, Default)]
pub struct VirtualKeypad {
    pub last_clicked_key: Option<i64>,
    captured: Option<i64>,
    repeat_at: Option<f64>,
}
impl VirtualKeypad {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn release(&mut self, state: &mut IdeAppState) {
        self.repeat_at = None;
        if let Some(code) = self.captured.take() {
            state.set_key_down(code, false);
            state.key_transitions.push((code, false));
        }
    }
    pub fn paint_at(
        &mut self,
        ui: &mut egui::Ui,
        state: &mut IdeAppState,
        origin: Pos2,
        scale: f32,
    ) {
        let program_input = if state.firmware_backend {
            state.firmware_input_enabled
        } else {
            matches!(
                state.vm_state,
                super::VmExecutionState::Running | super::VmExecutionState::Paused
            )
        };
        let frame = skin::Frame { origin, scale };
        let fonts = skin::LegendFonts::of(ui.ctx());
        let painter = ui.painter().clone();
        // The physical navigation mechanism has four directions, no center key.
        let center = skin::dpad::center(frame);
        let input = ui.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.interact_pos(),
                i.focused,
            )
        });
        if !input.1 || !input.3 {
            self.release(state);
        }
        let now = ui.input(|i| i.time);
        if !state.firmware_backend {
            if let (Some(code), Some(deadline)) = (self.captured, self.repeat_at) {
                if matches!(code, 2 | 7 | 8 | 12 | 19) {
                    if now >= deadline {
                        state.push_key_event(code);
                        self.repeat_at = Some(now + 0.075);
                    }
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(40));
                }
            }
        }
        let travel = state.skin.key_travel;
        let press_of = |ui: &egui::Ui, code: i64, pressed: bool| {
            if travel {
                ui.ctx()
                    .animate_bool_with_time(ui.id().with(("g1-travel", code)), pressed, 0.045)
            } else if pressed {
                1.0
            } else {
                0.0
            }
        };
        let mut pad = skin::dpad::PadLook::default();
        let mut caps = Vec::with_capacity(KEYS.len());
        for key in &KEYS {
            let dismiss_output = key.code == crate::keymap::KEY_ESC && state.can_dismiss_output();
            let enabled =
                program_input || (!state.firmware_backend && state.native.supports_key(key.code));
            let rect = key.rect(origin, scale);
            let response = ui.interact(rect, ui.id().with(("g1-key", key.code)), Sense::hover());
            let over = enabled
                && input.2.is_some_and(|pos| {
                    if key.directional() {
                        navigation_at(pos, center, scale) == Some(key.code)
                    } else {
                        rect.contains(pos)
                    }
                });
            if input.0 && over && self.captured.is_none() {
                state.calc_input_focus = true;
                ui.ctx().memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                });
                self.last_clicked_key = Some(key.code);
                self.captured = Some(key.code);
                self.repeat_at = Some(now + 0.45);
                if !state.firmware_backend && matches!(key.code, 2 | 7 | 8 | 12 | 19) {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(40));
                }
                state.set_key_down(key.code, true);
                state.key_transitions.push((key.code, true));
                state.push_key_event(key.code);
            }
            let pressed = state.keys_down.contains(&key.code)
                || (!state.firmware_backend
                    && ((key.code == 41 && state.native.shifted)
                        || (key.code == 36
                            && state.native.alpha != super::native::keys::AlphaMode::Off)));
            let press = press_of(ui, key.code, pressed);
            if key.directional() {
                if let Some(i) = skin::dpad::DIRECTIONS
                    .iter()
                    .position(|(code, _)| *code == key.code)
                {
                    pad.press[i] = press;
                }
                pad.enabled |= enabled;
                if over {
                    pad.hover = Some(key.code);
                }
                response.on_hover_text(key.label);
                continue;
            }
            response.on_hover_text(if dismiss_output {
                "Return to the caller; keep the program result and output history".into()
            } else if enabled {
                format!(
                    "{} · HP key {} · PC: {}",
                    key.label,
                    key.code,
                    crate::keymap::pc_key_labels(key.code).join(", ")
                )
            } else if state.firmware_backend {
                "Calculator input is reserved while the firmware compiles".into()
            } else {
                "This key is not available in the current calculator context.".into()
            });
            let latched = !state.firmware_backend
                && key.code == skin::key::SHIFT_CODE
                && state.native.shifted;
            caps.push((key, press, over, enabled, latched));
        }
        skin::dpad::paint(&painter, frame, pad);
        for &(key, press, hover, enabled, latched) in &caps {
            skin::key::paint(
                &painter,
                frame,
                &fonts,
                key,
                skin::key::KeyLook {
                    press,
                    hover,
                    enabled,
                    latched,
                },
            );
        }
        let peek = legend_peek(ui.ctx(), state.calc_input_focus);
        let opacity = ui.ctx().animate_bool_with_time(
            ui.id().with("g1-pc-legend"),
            state.skin.show_pc_keys || peek,
            0.12,
        );
        if opacity > 0.0 {
            for &(key, ..) in &caps {
                // Skip labels that only repeat the key's own legend (digits, +).
                if let Some(label) = crate::keymap::pc_key_label(key.code)
                    .filter(|label| label.replace('-', "−") != key.label.replace('-', "−"))
                {
                    skin::key::paint_pc_label(&painter, frame, &fonts, key, &label, opacity);
                }
            }
        }
    }
}

/// How long the chord modifier must be held before the PC legend appears.
pub const LEGEND_PEEK_DELAY: f64 = 0.35;

#[derive(Clone, Copy)]
struct PeekHold {
    since: f64,
    /// A chord was typed during the delay: the user is typing, not looking.
    used: bool,
}

/// Holding only the chord modifier (⌃ on macOS, Alt elsewhere) while the
/// calculator has the keyboard shows every key's PC binding.
fn legend_peek(ctx: &egui::Context, focused: bool) -> bool {
    let id = egui::Id::new("g1-pc-legend-hold");
    let (held, now, chorded) = ctx.input(|i| {
        (
            crate::keymap::mod_held(&i.modifiers),
            i.time,
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::Key { pressed: true, .. })),
        )
    });
    if !focused || !held {
        ctx.data_mut(|d| d.remove::<PeekHold>(id));
        return false;
    }
    let mut hold = ctx.data_mut(|d| {
        *d.get_temp_mut_or_insert_with(id, || PeekHold {
            since: now,
            used: false,
        })
    });
    let shown = now - hold.since >= LEGEND_PEEK_DELAY;
    if chorded && !shown {
        hold.used = true;
        ctx.data_mut(|d| d.insert_temp(id, hold));
    }
    if hold.used {
        return false;
    }
    if !shown {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(
            LEGEND_PEEK_DELAY - (now - hold.since),
        ));
    }
    shown
}

/// Four physical navigation sectors; the center has no click action.
pub fn navigation_at(point: Pos2, center: Pos2, scale: f32) -> Option<i64> {
    let d = (point - center) / scale;
    let radius = d.length();
    if !(10.0..=42.0).contains(&radius) {
        return None;
    }
    Some(if d.x.abs() > d.y.abs() {
        if d.x < 0.0 { 7 } else { 8 }
    } else if d.y < 0.0 {
        2
    } else {
        12
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pointer_press(state: &mut IdeAppState, code: i64) {
        let ctx = egui::Context::default();
        let origin = Pos2::new(10.0, 10.0);
        let point = KEYS
            .iter()
            .find(|key| key.code == code)
            .unwrap()
            .rect(origin, 1.0)
            .center();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(420.0, 850.0))),
            events: vec![
                egui::Event::PointerMoved(point),
                egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        let mut keypad = VirtualKeypad::new();
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| keypad.paint_at(ui, state, origin, 1.0));
        });
    }

    #[test]
    fn finished_native_esc_is_a_view_action_and_running_esc_remains_program_input() {
        let mut finished = IdeAppState {
            vm_state: super::super::VmExecutionState::Terminated,
            ..Default::default()
        };
        finished.native.view = super::super::native::NativeView::ProgramOutput;
        pointer_press(&mut finished, crate::keymap::KEY_ESC);
        assert!(finished.take_actions().is_empty());
        assert_eq!(finished.key_events, [crate::keymap::KEY_ESC]);
        finished.key_events.clear();
        finished.key_transitions.clear();
        finished.clear_held_keys();
        pointer_press(&mut finished, crate::keymap::KEY_ENTER);
        assert!(finished.take_actions().is_empty() && finished.key_events.is_empty());

        for firmware in [false, true] {
            let mut running = IdeAppState {
                firmware_backend: firmware,
                vm_state: super::super::VmExecutionState::Running,
                ..Default::default()
            };
            pointer_press(&mut running, crate::keymap::KEY_ESC);
            assert!(running.take_actions().is_empty());
            assert_eq!(running.key_events, [crate::keymap::KEY_ESC]);
            assert_eq!(running.key_transitions, [(crate::keymap::KEY_ESC, true)]);
        }
    }

    #[test]
    fn key_legends_and_codes_agree_with_the_keymap_table() {
        for key in KEYS {
            let m = crate::keymap::lookup_by_ppl_code(key.code as i32).unwrap();
            assert_eq!(m.device_code, key.device_code, "{}", key.label);
            assert_eq!(m.primary_label, key.label, "{}", key.code);
            assert_eq!(m.secondary_label, key.secondary, "{}", key.label);
            assert_eq!(m.alpha_label, key.alpha, "{}", key.label);
        }
    }

    #[test]
    fn authentic_geometry_and_codes_are_complete() {
        let mut seen = std::collections::HashSet::new();
        for key in KEYS {
            assert!(seen.insert(key.code));
            let r = key.rect(Pos2::ZERO, 1.0);
            assert!(r.is_positive() && r.right() <= 381.0 && r.bottom() <= 797.0);
            for other in KEYS
                .iter()
                .filter(|k| k.code > key.code && !k.directional() && !key.directional())
            {
                assert!(
                    !r.intersects(other.rect(Pos2::ZERO, 1.0)),
                    "{} overlaps {}",
                    key.label,
                    other.label
                );
            }
        }
        assert_eq!(seen.len(), 51);
        assert_eq!(KEYS[5].device_code, 0xE047);
        assert_eq!(KEYS[30].bounds, [242.0, 516.0, 347.0, 555.0]);
        assert!(
            KEYS[30].rect(Pos2::ZERO, 1.0).width() > 2.0 * KEYS[26].rect(Pos2::ZERO, 1.0).width()
        );
        assert!(KEYS[32].rect(Pos2::ZERO, 1.0).width() > KEYS[31].rect(Pos2::ZERO, 1.0).width());
    }

    #[test]
    fn holding_the_chord_modifier_peeks_at_the_pc_legend() {
        let chord = if cfg!(target_os = "macos") {
            egui::Modifiers::CTRL
        } else {
            egui::Modifiers::ALT
        };
        let ctx = egui::Context::default();
        let frame = |time: f64, modifiers, events: Vec<egui::Event>, focused| {
            let mut shown = false;
            let input = egui::RawInput {
                time: Some(time),
                modifiers,
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| shown = legend_peek(ctx, focused));
            shown
        };
        assert!(!frame(0.0, chord, vec![], true));
        assert!(!frame(0.2, chord, vec![], true));
        assert!(frame(0.4, chord, vec![], true));
        assert!(!frame(0.5, egui::Modifiers::NONE, vec![], true));
        // Not while the editor has the keyboard.
        assert!(!frame(1.0, chord, vec![], false));
        assert!(!frame(1.5, chord, vec![], false));
        // A quick chord means typing, not looking: no flash of the legend.
        let s = egui::Event::Key {
            key: egui::Key::S,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: chord,
        };
        assert!(!frame(2.0, egui::Modifiers::NONE, vec![], true));
        assert!(!frame(2.1, chord, vec![], true));
        assert!(!frame(2.2, chord, vec![s], true));
        assert!(!frame(2.8, chord, vec![], true));
    }
}
