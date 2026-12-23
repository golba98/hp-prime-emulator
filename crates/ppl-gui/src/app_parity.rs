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

/// The key that types `letter` (`A` to `Z`) after Alpha.
pub fn letter_key(letter: char) -> Option<u8> {
    let mut text = [0; 4];
    let text = letter.encode_utf8(&mut text);
    letter.is_ascii_uppercase().then_some(())?;
    crate::keymap::KEY_MAPPINGS
        .iter()
        .find(|mapping| mapping.alpha_label == text)
        .map(|mapping| mapping.physical_id)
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
    may_run_programs: bool,
}

/// How long the screen of a running program must hold still before it counts
/// as waiting for input.
const RUNNING_QUIET: Duration = Duration::from_millis(700);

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
            may_run_programs: false,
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

    /// Stores a program under `name`, as one received over USB is stored:
    /// nothing runs and nothing opens in the IDE.
    pub fn install_program(&mut self, name: &str, source: &str) -> Result<(), String> {
        self.app.controller.mutate_memory(|memory| {
            memory
                .store_program(name, source.to_owned())
                .map_err(|e| e.to_string())
        })?;
        self.may_run_programs = true;
        self.settle();
        Ok(())
    }

    /// Whether a program, calculation or compile is still in progress. A
    /// program that waits for input counts as running.
    pub fn running(&self) -> bool {
        self.app.execution_busy()
    }

    /// Runs frames until the calculator has nothing left to do: no program,
    /// calculation or compile in progress and a screen that stopped changing.
    /// A program that waits for input never gets there, so an unchanged
    /// screen for [`RUNNING_QUIET`] also counts once a program is installed.
    pub fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut quiet = 0;
        let mut unchanged_since = Instant::now();
        let mut last = None;
        while quiet < 4 && Instant::now() < deadline {
            self.run_frame();
            let frame = self.frame();
            let pending = !self.app.state.pending_actions.is_empty();
            let busy = self.running() || pending;
            let unchanged = last.as_ref() == Some(&frame);
            if !unchanged {
                unchanged_since = Instant::now();
            }
            if !busy && unchanged {
                quiet += 1;
            } else {
                quiet = 0;
                if self.may_run_programs && !pending && unchanged_since.elapsed() >= RUNNING_QUIET {
                    return;
                }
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

    /// Holds one key for `time` before releasing it, so key repeat shows.
    /// Frames run at their real pace: repeat follows the clock.
    pub fn hold(&mut self, code: u8, time: Duration) {
        let code = i64::from(code);
        self.app.state.set_key_down(code, true);
        self.app.state.key_transitions.push((code, true));
        self.app.state.push_key_event(code);
        self.run_for(time);
        self.app.state.set_key_down(code, false);
        self.app.state.key_transitions.push((code, false));
        self.run_frame();
        self.settle();
    }

    /// Lets the calculator run for `time` without touching it.
    pub fn wait(&mut self, time: Duration) {
        self.run_for(time);
    }

    fn run_for(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.run_frame();
            std::thread::sleep(Duration::from_millis(16));
        }
    }

    /// Touches the screen at a 320x240 position and lifts again, as a click
    /// on the calculator's screen does.
    pub fn touch(&mut self, x: u16, y: u16) {
        self.drag((x, y), (x, y), 1);
    }

    /// Touches at `from`, moves to `to` in `moves` steps and lifts there.
    pub fn drag(&mut self, from: (u16, u16), to: (u16, u16), moves: u16) {
        let lcd = self.app.display.last_display_rect;
        let at = |(x, y): (f32, f32)| {
            egui::pos2(
                lcd.min.x + (x + 0.5) * lcd.width() / 320.0,
                lcd.min.y + (y + 0.5) * lcd.height() / 240.0,
            )
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let float = |(x, y): (u16, u16)| (f32::from(x), f32::from(y));
        let ((x0, y0), (x1, y1)) = (float(from), float(to));
        let start = at((x0, y0));
        self.run_frame_with(vec![egui::Event::PointerMoved(start), button(start, true)]);
        if from == to {
            self.run_frame();
        } else {
            for step in 1..=moves.max(1) {
                let part = f32::from(step) / f32::from(moves.max(1));
                let pos = at((x0 + (x1 - x0) * part, y0 + (y1 - y0) * part));
                self.run_frame_with(vec![egui::Event::PointerMoved(pos)]);
            }
        }
        self.run_frame_with(vec![button(at((x1, y1)), false)]);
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
        // Every letter has its own key.
        let letters: std::collections::BTreeSet<_> =
            ('A'..='Z').map(|c| letter_key(c).unwrap()).collect();
        assert_eq!(letters.len(), 26);
        assert_eq!(letter_key('A'), Some(crate::keymap::KEY_VARS as u8));
        assert_eq!((letter_key('a'), letter_key('1')), (None, None));
        assert_eq!(device_code(51), None);
    }
}
