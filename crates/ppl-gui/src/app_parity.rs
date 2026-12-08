//! The Native calculator driven without a window, for `ppl parity`.
//!
//! The harness presses the same keys on this calculator and on the G1
//! firmware and compares the two 320x240 screens exactly. This driver runs
//! the application's ordinary frames against an `egui` context that has no
//! window behind it, presses keys the way the on-screen keypad does, and
//! reads the screen from the pixel buffer the calculator painted. A page
//! that is drawn with desktop widgets has no such buffer; that is reported
//! as [`NativeFrame::Widgets`], never guessed at.
use super::*;

/// Script names of the 51 keys, by physical key code.
pub const KEY_NAMES: [&str; 51] = [
    "APPS", "SYMB", "UP", "HELP", "ESC", "HOME", "PLOT", "LEFT", "RIGHT", "VIEW", "CAS", "NUM",
    "DOWN", "MENU", "VARS", "TOOLBOX", "TEMPLATE", "XTN", "ABC", "DEL", "POW", "SIN", "COS", "TAN",
    "LN", "LOG", "SQR", "NEG", "PAREN", "COMMA", "ENTER", "EEX", "7", "8", "9", "DIV", "ALPHA",
    "4", "5", "6", "TIMES", "SHIFT", "1", "2", "3", "MINUS", "ON", "0", "DOT", "SPACE", "PLUS",
];

/// The physical key code for a script name. `+ - * / . ,` are accepted for
/// the keys that carry them.
pub fn key_code(name: &str) -> Option<u8> {
    let name = match name {
        "+" => "PLUS",
        "-" => "MINUS",
        "*" => "TIMES",
        "/" => "DIV",
        "." => "DOT",
        "," => "COMMA",
        other => other,
    };
    KEY_NAMES
        .iter()
        .position(|known| known.eq_ignore_ascii_case(name))
        .map(|code| code as u8)
}

/// The firmware's scan code for a physical key code.
pub fn device_code(code: u8) -> Option<u16> {
    crate::keymap::lookup_by_physical(code).map(|mapping| mapping.device_code)
}

/// What the Native calculator shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeFrame {
    /// 320x240 pixels, `0x00RRGGBB`, row by row.
    Pixels(Vec<u32>),
    /// The named page is drawn with desktop widgets and has no screen
    /// pixels to compare.
    Widgets(String),
}

/// A Native calculator without a window.
pub struct NativeCalculator {
    app: IdeDesktopApp,
    ctx: egui::Context,
    time: f64,
}

impl NativeCalculator {
    /// A calculator on the Native profile and firmware font resource that
    /// the environment names. The caller points both at scratch locations
    /// before calling this; nothing here chooses a user profile itself.
    pub fn new() -> Self {
        let ctx = egui::Context::default();
        theme::apply_theme(&ctx);
        let mut app = IdeDesktopApp::for_window();
        app.presentation = Presentation::Calculator;
        app.state.engine_choice = crate::ide::EngineChoice::Native;
        app.initialize_native_memory();
        app.refresh_native_fonts(&ctx);
        app.state.queue_action(IdeAction::NativeHome);
        let mut calculator = Self {
            app,
            ctx,
            time: 0.0,
        };
        calculator.settle();
        calculator
    }

    /// Whether the calculator draws with the firmware's own fonts. Without
    /// them its pixels cannot equal the firmware's.
    pub fn has_firmware_fonts(&self) -> bool {
        self.app.native_fonts.selected.is_some()
    }

    fn run_frame(&mut self) {
        self.run_frame_with(Vec::new());
    }

    fn run_frame_with(&mut self, events: Vec<egui::Event>) {
        self.time += 1.0 / 60.0;
        let size = crate::ide::calc_window::window_size(1.0);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            time: Some(self.time),
            focused: true,
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        let _ = self.ctx.run(input, |ctx| app.run_frame(ctx));
    }

    /// Runs frames until the calculator has nothing left to do: no program,
    /// calculation or compile in progress and a screen that stopped changing.
    pub fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut quiet = 0;
        let mut last = None;
        while quiet < 4 && Instant::now() < deadline {
            self.run_frame();
            let frame = self.frame();
            let busy = self.app.execution_busy() || !self.app.state.pending_actions.is_empty();
            if !busy && last.as_ref() == Some(&frame) {
                quiet += 1;
            } else {
                quiet = 0;
                if busy {
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            last = Some(frame);
        }
    }

    /// Presses and releases one key, as a tap on the on-screen keypad does,
    /// and waits for the calculator to settle.
    pub fn press(&mut self, code: u8) {
        let code = i64::from(code);
        self.app.state.set_key_down(code, true);
        self.app.state.key_transitions.push((code, true));
        self.app.state.push_key_event(code);
        self.run_frame();
        self.app.state.set_key_down(code, false);
        self.app.state.key_transitions.push((code, false));
        self.run_frame();
        self.settle();
    }

    /// Touches the screen at a 320x240 position and lifts again, as a click
    /// on the calculator's screen does.
    pub fn touch(&mut self, x: u16, y: u16) {
        let lcd = self.app.display.last_display_rect;
        let pos = egui::pos2(
            lcd.min.x + (f32::from(x) + 0.5) * lcd.width() / 320.0,
            lcd.min.y + (f32::from(y) + 0.5) * lcd.height() / 240.0,
        );
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.run_frame_with(vec![egui::Event::PointerMoved(pos), button(true)]);
        self.run_frame();
        self.run_frame_with(vec![button(false)]);
        self.settle();
    }

    /// The screen as the calculator painted it.
    pub fn frame(&self) -> NativeFrame {
        if let Some(page) = self.app.native_tools.page {
            return match self.app.native_tools.painted_frame() {
                Some(pixels) => NativeFrame::Pixels(pixels.to_vec()),
                None => NativeFrame::Widgets(format!("{page:?}")),
            };
        }
        // The window paints inside the firmware fonts; so does this.
        let paint = || self.app.native_display_frame().0;
        let grob = match self.app.native_fonts.selected.clone() {
            Some(fonts) => ppl_graphics::text::with_prime_fonts(fonts, paint)
                .unwrap_or_else(|_| self.app.native_display_frame().0),
            None => paint(),
        };
        NativeFrame::Pixels(grob.pixels().iter().map(|p| p & 0x00ff_ffff).collect())
    }
}

impl Default for NativeCalculator {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_has_one_name_and_a_firmware_code() {
        for (code, name) in KEY_NAMES.iter().enumerate() {
            assert_eq!(key_code(name), Some(code as u8), "{name}");
            assert_eq!(key_code(&name.to_lowercase()), Some(code as u8), "{name}");
            assert!(device_code(code as u8).is_some(), "{name}");
        }
        assert_eq!(key_code("+"), Some(crate::keymap::KEY_PLUS as u8));
        assert_eq!(key_code("-"), Some(crate::keymap::KEY_MINUS as u8));
        assert_eq!(key_code("*"), Some(crate::keymap::KEY_TIMES as u8));
        assert_eq!(key_code("/"), Some(crate::keymap::KEY_DIV as u8));
        assert_eq!(key_code("."), Some(crate::keymap::KEY_DOT as u8));
        assert_eq!(key_code(","), Some(crate::keymap::KEY_COMMA as u8));
        assert_eq!(key_code("ENTER"), Some(crate::keymap::KEY_ENTER as u8));
        assert_eq!(key_code("ON"), Some(crate::keymap::KEY_ON as u8));
        assert_eq!(key_code("nope"), None);
        assert_eq!(device_code(51), None);
    }
}
