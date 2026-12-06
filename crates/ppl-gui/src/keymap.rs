//! HP Prime keyboard mapping (0–50 grid) to PC keyboard events.
//!
//! One table, [`BINDINGS`], maps PC keys to the calculator's 51 keys for the
//! IDE, the standalone calculator window and the winit runner. Printable
//! keys are typed text; every other calculator key has a named key or a
//! chord with [`Chord::Mod`] (⌃ on macOS, Alt elsewhere).

use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};

// HP Prime key code constants (0–50)
pub const KEY_APPS: i64 = 0;
pub const KEY_SYMB: i64 = 1;
pub const KEY_UP: i64 = 2;
pub const KEY_HELP: i64 = 3;
pub const KEY_ESC: i64 = 4;
pub const KEY_HOME: i64 = 5;
pub const KEY_PLOT: i64 = 6;
pub const KEY_LEFT: i64 = 7;
pub const KEY_RIGHT: i64 = 8;
pub const KEY_VIEW: i64 = 9;
pub const KEY_CAS: i64 = 10;
pub const KEY_NUM: i64 = 11;
pub const KEY_DOWN: i64 = 12;
pub const KEY_MENU: i64 = 13;
pub const KEY_VARS: i64 = 14;
pub const KEY_TOOLBOX: i64 = 15;
pub const KEY_TEMPLATE: i64 = 16;
pub const KEY_XTN: i64 = 17;
pub const KEY_ABC: i64 = 18;
pub const KEY_DEL: i64 = 19;
pub const KEY_POW: i64 = 20;
pub const KEY_SIN: i64 = 21;
pub const KEY_COS: i64 = 22;
pub const KEY_TAN: i64 = 23;
pub const KEY_LN: i64 = 24;
pub const KEY_LOG: i64 = 25;
pub const KEY_SQR: i64 = 26;
pub const KEY_NEG: i64 = 27;
pub const KEY_PAREN: i64 = 28;
pub const KEY_COMMA: i64 = 29;
pub const KEY_ENTER: i64 = 30;
pub const KEY_EEX: i64 = 31;
pub const KEY_7: i64 = 32;
pub const KEY_8: i64 = 33;
pub const KEY_9: i64 = 34;
pub const KEY_DIV: i64 = 35;
pub const KEY_ALPHA: i64 = 36;
pub const KEY_4: i64 = 37;
pub const KEY_5: i64 = 38;
pub const KEY_6: i64 = 39;
pub const KEY_TIMES: i64 = 40;
pub const KEY_SHIFT: i64 = 41;
pub const KEY_1: i64 = 42;
pub const KEY_2: i64 = 43;
pub const KEY_3: i64 = 44;
pub const KEY_MINUS: i64 = 45;
pub const KEY_ON: i64 = 46;
pub const KEY_0: i64 = 47;
pub const KEY_DOT: i64 = 48;
pub const KEY_SPACE: i64 = 49;
/// Historical alias for physical key 49. Ans is Shift+Plus, not an extra key.
pub const KEY_ANS: i64 = KEY_SPACE;
pub const KEY_PLUS: i64 = 50;

/// Human-readable name for an HP Prime key code.
pub fn hp_key_name(code: i64) -> Option<&'static str> {
    match code {
        KEY_APPS => Some("Apps"),
        KEY_SYMB => Some("Symb"),
        KEY_UP => Some("Up"),
        KEY_HELP => Some("Help"),
        KEY_ESC => Some("Esc"),
        KEY_HOME => Some("Home"),
        KEY_PLOT => Some("Plot"),
        KEY_LEFT => Some("Left"),
        KEY_RIGHT => Some("Right"),
        KEY_VIEW => Some("View"),
        KEY_CAS => Some("CAS"),
        KEY_NUM => Some("Num"),
        KEY_DOWN => Some("Down"),
        KEY_MENU => Some("Menu"),
        KEY_VARS => Some("Vars"),
        KEY_TOOLBOX => Some("Toolbox"),
        KEY_TEMPLATE => Some("Template"),
        KEY_XTN => Some("X,T,θ,N"),
        KEY_ABC => Some("a b/c"),
        KEY_DEL => Some("Del/Backspace"),
        KEY_POW => Some("x^y"),
        KEY_SIN => Some("SIN"),
        KEY_COS => Some("COS"),
        KEY_TAN => Some("TAN"),
        KEY_LN => Some("LN"),
        KEY_LOG => Some("LOG"),
        KEY_SQR => Some("x²"),
        KEY_NEG => Some("+/-"),
        KEY_PAREN => Some("( )"),
        KEY_COMMA => Some(","),
        KEY_ENTER => Some("Enter"),
        KEY_EEX => Some("EEX"),
        KEY_7 => Some("7"),
        KEY_8 => Some("8"),
        KEY_9 => Some("9"),
        KEY_DIV => Some("÷"),
        KEY_ALPHA => Some("Alpha"),
        KEY_4 => Some("4"),
        KEY_5 => Some("5"),
        KEY_6 => Some("6"),
        KEY_TIMES => Some("×"),
        KEY_SHIFT => Some("Shift"),
        KEY_1 => Some("1"),
        KEY_2 => Some("2"),
        KEY_3 => Some("3"),
        KEY_MINUS => Some("-"),
        KEY_ON => Some("On"),
        KEY_0 => Some("0"),
        KEY_DOT => Some("."),
        KEY_ANS => Some("Space"),
        KEY_PLUS => Some("+"),
        _ => None,
    }
}

/// Maps a winit keyboard event to an HP Prime key code (0–50).
///
/// Priority:
/// 1. Logical `NamedKey` (Enter, Escape, arrows, Backspace, F1–F12, …)
/// 2. The logical (layout-aware) character, when it is an HP key: so
///    Shift+8 on a US layout (`*`) gives × and Shift+= (`+`) gives +.
/// 3. The physical key position (number row, numpad, letter shortcuts), so
///    digits still work on layouts whose unshifted number row types symbols.
pub fn map_winit_key(logical: &Key, physical: PhysicalKey, text: Option<&str>) -> Option<i64> {
    // 1. Check logical NamedKey: the shared table, plus modifier keys,
    //    which act as the calculator's own Shift and Alpha in this runner.
    if let Key::Named(named) = logical {
        let code = named_pc_key(named).and_then(egui_key_to_hp);
        if code.is_some() {
            return code;
        }
    }

    // 2. The logical character (or the event text) when it is an HP key.
    let typed = match logical {
        Key::Character(smol) => Some(smol.as_str()),
        _ => text,
    };
    if let Some(code) = typed.and_then(map_char) {
        return Some(code);
    }

    // 3. Physical KeyCode
    if let PhysicalKey::Code(key_code) = physical {
        return map_physical(key_code);
    }
    None
}

/// HP key for a typed character.
pub fn map_char(s: &str) -> Option<i64> {
    match s {
        "0" => Some(KEY_0),
        "1" => Some(KEY_1),
        "2" => Some(KEY_2),
        "3" => Some(KEY_3),
        "4" => Some(KEY_4),
        "5" => Some(KEY_5),
        "6" => Some(KEY_6),
        "7" => Some(KEY_7),
        "8" => Some(KEY_8),
        "9" => Some(KEY_9),
        "+" => Some(KEY_PLUS),
        "-" => Some(KEY_MINUS),
        "*" => Some(KEY_TIMES),
        "/" => Some(KEY_DIV),
        "=" => Some(KEY_ENTER),
        "." => Some(KEY_DOT),
        "," => Some(KEY_COMMA),
        "(" | ")" => Some(KEY_PAREN),
        "^" => Some(KEY_POW),
        " " => Some(KEY_ANS),
        "x" | "X" => Some(KEY_TIMES),
        _ => None,
    }
}

/// Modifiers a PC binding needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Chord {
    /// No modifier.
    Plain,
    /// Desktop Shift.
    Shift,
    /// The calculator chord modifier: ⌃ Control on macOS, Alt elsewhere
    /// (⌘/Ctrl stay application commands; ⌥ on macOS types characters).
    Mod,
}

/// One PC key binding for a calculator key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    pub key: egui::Key,
    pub chord: Chord,
    pub code: i64,
}

const fn bind(key: egui::Key, chord: Chord, code: i64) -> Binding {
    Binding { key, chord, code }
}

/// The single PC keyboard table, shared by the IDE, the standalone
/// calculator window and (for named keys) the winit runner.
///
/// Printable keys (digits, letters, operators) normally arrive as typed
/// text; their `Plain` entries apply only when a key event has no text.
pub const BINDINGS: &[Binding] = {
    use Chord::{Mod, Plain, Shift};
    use egui::Key as K;
    &[
        // Navigation and editing.
        bind(K::ArrowUp, Plain, KEY_UP),
        bind(K::ArrowDown, Plain, KEY_DOWN),
        bind(K::ArrowLeft, Plain, KEY_LEFT),
        bind(K::ArrowRight, Plain, KEY_RIGHT),
        bind(K::Escape, Plain, KEY_ESC),
        bind(K::Enter, Plain, KEY_ENTER),
        bind(K::Backspace, Plain, KEY_DEL),
        bind(K::Delete, Plain, KEY_DEL),
        bind(K::Home, Plain, KEY_HOME),
        bind(K::Tab, Plain, KEY_ALPHA),
        bind(K::Tab, Shift, KEY_SHIFT),
        // Function keys, as on HP's own Virtual Calculator.
        bind(K::F1, Plain, KEY_APPS),
        bind(K::F2, Plain, KEY_SYMB),
        bind(K::F3, Plain, KEY_HELP),
        bind(K::F4, Plain, KEY_HOME),
        bind(K::F5, Plain, KEY_PLOT),
        bind(K::F6, Plain, KEY_VIEW),
        bind(K::F7, Plain, KEY_CAS),
        bind(K::F8, Plain, KEY_NUM),
        bind(K::F9, Plain, KEY_MENU),
        bind(K::F11, Plain, KEY_POW),
        bind(K::F12, Plain, KEY_ON),
        bind(K::PageUp, Plain, KEY_PLOT),
        bind(K::PageDown, Plain, KEY_NUM),
        bind(K::End, Plain, KEY_MENU),
        // Chords: every calculator key without a character of its own.
        bind(K::A, Mod, KEY_APPS),
        bind(K::S, Mod, KEY_SYMB),
        bind(K::P, Mod, KEY_PLOT),
        bind(K::N, Mod, KEY_NUM),
        bind(K::H, Mod, KEY_HOME),
        bind(K::Slash, Mod, KEY_HELP),
        bind(K::C, Mod, KEY_CAS),
        bind(K::V, Mod, KEY_VIEW),
        bind(K::M, Mod, KEY_MENU),
        bind(K::R, Mod, KEY_VARS),
        bind(K::B, Mod, KEY_TOOLBOX),
        bind(K::U, Mod, KEY_TEMPLATE),
        bind(K::X, Mod, KEY_XTN),
        bind(K::F, Mod, KEY_ABC),
        bind(K::W, Mod, KEY_POW),
        bind(K::I, Mod, KEY_SIN),
        bind(K::O, Mod, KEY_COS),
        bind(K::T, Mod, KEY_TAN),
        bind(K::L, Mod, KEY_LN),
        bind(K::G, Mod, KEY_LOG),
        bind(K::Q, Mod, KEY_SQR),
        bind(K::Z, Mod, KEY_NEG),
        bind(K::E, Mod, KEY_EEX),
        bind(K::Enter, Mod, KEY_ON),
        // Fallbacks for printable keys whose event carries no text.
        bind(K::Num0, Plain, KEY_0),
        bind(K::Num1, Plain, KEY_1),
        bind(K::Num2, Plain, KEY_2),
        bind(K::Num3, Plain, KEY_3),
        bind(K::Num4, Plain, KEY_4),
        bind(K::Num5, Plain, KEY_5),
        bind(K::Num6, Plain, KEY_6),
        bind(K::Num7, Plain, KEY_7),
        bind(K::Num8, Plain, KEY_8),
        bind(K::Num9, Plain, KEY_9),
        bind(K::Plus, Plain, KEY_PLUS),
        bind(K::Minus, Plain, KEY_MINUS),
        bind(K::Slash, Plain, KEY_DIV),
        bind(K::Period, Plain, KEY_DOT),
        bind(K::Comma, Plain, KEY_COMMA),
        bind(K::Equals, Plain, KEY_ENTER),
        bind(K::Space, Plain, KEY_ANS),
        bind(K::X, Plain, KEY_TIMES),
        bind(K::S, Plain, KEY_SIN),
        bind(K::C, Plain, KEY_COS),
        bind(K::T, Plain, KEY_TAN),
        bind(K::L, Plain, KEY_LN),
        bind(K::E, Plain, KEY_EEX),
    ]
};

/// Whether the calculator chord modifier is held (⌃ on macOS, Alt elsewhere).
pub fn mod_held(m: &egui::Modifiers) -> bool {
    if cfg!(target_os = "macos") {
        m.ctrl && !m.mac_cmd
    } else {
        m.alt && !m.ctrl
    }
}

/// Short name of the chord modifier for legends and help.
pub const MOD_LABEL: &str = if cfg!(target_os = "macos") {
    "⌃"
} else {
    "Alt+"
};

/// Whether a key normally produces typed text (and so belongs to text entry
/// rather than to a calculator key, unless a chord modifier is held).
pub fn types_text(key: egui::Key) -> bool {
    use egui::Key as K;
    matches!(
        key,
        K::Num0
            | K::Num1
            | K::Num2
            | K::Num3
            | K::Num4
            | K::Num5
            | K::Num6
            | K::Num7
            | K::Num8
            | K::Num9
            | K::Plus
            | K::Minus
            | K::Slash
            | K::Backslash
            | K::Period
            | K::Comma
            | K::Equals
            | K::Space
            | K::Colon
            | K::Semicolon
            | K::Quote
            | K::Backtick
            | K::OpenBracket
            | K::CloseBracket
            | K::OpenCurlyBracket
            | K::CloseCurlyBracket
            | K::Pipe
            | K::Questionmark
            | K::Exclamationmark
    ) || key.name().len() == 1 && key.name().chars().all(|c| c.is_ascii_uppercase())
}

/// A resolved calculator key press: the key, and whether calculator Shift
/// must be pressed first (desktop Shift with a calculator key).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalcPress {
    pub code: i64,
    pub with_shift: bool,
}

/// The calculator key for a PC key event, or `None` when it is not one
/// (including printable keys, which are typed text unless chorded).
pub fn binding_for(key: egui::Key, mods: egui::Modifiers) -> Option<CalcPress> {
    let find = |chord| {
        BINDINGS
            .iter()
            .find(|b| b.key == key && b.chord == chord)
            .map(|b| b.code)
    };
    if mods.command && !mod_held(&mods) {
        return None;
    }
    if mod_held(&mods) {
        return find(Chord::Mod).map(|code| CalcPress {
            code,
            with_shift: mods.shift,
        });
    }
    if types_text(key) {
        return None;
    }
    if mods.shift {
        if let Some(code) = find(Chord::Shift) {
            return Some(CalcPress {
                code,
                with_shift: false,
            });
        }
        return find(Chord::Plain).map(|code| CalcPress {
            code,
            with_shift: true,
        });
    }
    find(Chord::Plain).map(|code| CalcPress {
        code,
        with_shift: false,
    })
}

/// The calculator key a printable PC key stands for when its event
/// carries no text (synthetic input, some IMEs).
pub fn text_key_fallback(key: egui::Key) -> Option<i64> {
    types_text(key)
        .then(|| {
            BINDINGS
                .iter()
                .find(|b| b.key == key && b.chord == Chord::Plain)
                .map(|b| b.code)
        })
        .flatten()
}

/// Remembers which calculator key each held PC key pressed, so a release
/// reaches the same key even if modifiers changed in between.
#[derive(Debug, Default, Clone)]
pub struct PcKeyTracker {
    held: std::collections::HashMap<egui::Key, i64>,
}

impl PcKeyTracker {
    pub fn press(&mut self, key: egui::Key, code: i64) {
        self.held.insert(key, code);
    }
    /// The calculator key to release for this PC key, if it pressed one.
    pub fn release(&mut self, key: egui::Key) -> Option<i64> {
        self.held.remove(&key)
    }
    pub fn clear(&mut self) {
        self.held.clear();
    }
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }
}

/// The PC keys for calculator key `code`, best first, for the legend
/// overlay and tooltips: a chord or named key, else the character to type.
pub fn pc_key_labels(code: i64) -> Vec<String> {
    let mut labels = Vec::new();
    for b in BINDINGS.iter().filter(|b| b.code == code) {
        let label = match (b.chord, b.key) {
            (Chord::Mod, key) => format!("{MOD_LABEL}{}", key_label(key)),
            (Chord::Shift, key) => format!("⇧{}", key_label(key)),
            (Chord::Plain, key) if !types_text(key) => key_label(key),
            _ => continue,
        };
        if !labels.contains(&label) {
            labels.push(label);
        }
    }
    labels.sort_by_key(|l| {
        (
            !l.starts_with(MOD_LABEL),
            l.starts_with('F') && l.len() <= 3,
        )
    });
    if let Some(typed) = typed_label(code) {
        labels.insert(0, typed.to_owned());
    }
    labels
}

/// The one-line PC label printed on a calculator key.
pub fn pc_key_label(code: i64) -> Option<String> {
    pc_key_labels(code).into_iter().next()
}

fn key_label(key: egui::Key) -> String {
    use egui::Key as K;
    match key {
        K::ArrowUp => "↑".into(),
        K::ArrowDown => "↓".into(),
        K::ArrowLeft => "←".into(),
        K::ArrowRight => "→".into(),
        K::Enter => "⏎".into(),
        K::Backspace => "⌫".into(),
        K::Delete => "⌦".into(),
        K::Escape => "Esc".into(),
        K::Tab => "Tab".into(),
        K::PageUp => "PgUp".into(),
        K::PageDown => "PgDn".into(),
        other => other.symbol_or_name().into(),
    }
}

/// The character typed for keys that have one.
fn typed_label(code: i64) -> Option<&'static str> {
    Some(match code {
        KEY_0 => "0",
        KEY_1 => "1",
        KEY_2 => "2",
        KEY_3 => "3",
        KEY_4 => "4",
        KEY_5 => "5",
        KEY_6 => "6",
        KEY_7 => "7",
        KEY_8 => "8",
        KEY_9 => "9",
        KEY_PLUS => "+",
        KEY_MINUS => "-",
        KEY_TIMES => "*",
        KEY_DIV => "/",
        KEY_DOT => ".",
        KEY_COMMA => ",",
        KEY_PAREN => "(",
        KEY_POW => "^",
        KEY_ANS => "Space",
        _ => return None,
    })
}

/// Unified key translation mapping across physical ID, native PPL code,
/// firmware scan code, labels, and PC keyboard shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyMapping {
    pub physical_id: u8,
    pub ppl_code: i32,
    pub device_code: u16,
    pub primary_label: &'static str,
    pub secondary_label: &'static str,
    pub alpha_label: &'static str,
    pub pc_key: Option<egui::Key>,
}

pub const KEY_MAPPINGS: [KeyMapping; 51] = [
    KeyMapping {
        physical_id: 0,
        ppl_code: 0,
        device_code: 0x00B1,
        primary_label: "Apps",
        secondary_label: "Info",
        alpha_label: "",
        pc_key: Some(egui::Key::F1),
    },
    KeyMapping {
        physical_id: 1,
        ppl_code: 1,
        device_code: 0x0091,
        primary_label: "Symb",
        secondary_label: "Setup",
        alpha_label: "",
        pc_key: Some(egui::Key::F2),
    },
    KeyMapping {
        physical_id: 2,
        ppl_code: 2,
        device_code: 0x0003,
        primary_label: "Up",
        secondary_label: "",
        alpha_label: "",
        pc_key: Some(egui::Key::ArrowUp),
    },
    KeyMapping {
        physical_id: 3,
        ppl_code: 3,
        device_code: 0x0095,
        primary_label: "Help",
        secondary_label: "User",
        alpha_label: "",
        pc_key: Some(egui::Key::F3),
    },
    KeyMapping {
        physical_id: 4,
        ppl_code: 4,
        device_code: 0x0001,
        primary_label: "Esc",
        secondary_label: "Clear",
        alpha_label: "",
        pc_key: Some(egui::Key::Escape),
    },
    KeyMapping {
        physical_id: 5,
        ppl_code: 5,
        device_code: 0xE047,
        primary_label: "Home",
        secondary_label: "Settings",
        alpha_label: "",
        pc_key: Some(egui::Key::Home),
    },
    KeyMapping {
        physical_id: 6,
        ppl_code: 6,
        device_code: 0x00B2,
        primary_label: "Plot",
        secondary_label: "Setup",
        alpha_label: "",
        pc_key: Some(egui::Key::PageUp),
    },
    KeyMapping {
        physical_id: 7,
        ppl_code: 7,
        device_code: 0x0002,
        primary_label: "Left",
        secondary_label: "",
        alpha_label: "",
        pc_key: Some(egui::Key::ArrowLeft),
    },
    KeyMapping {
        physical_id: 8,
        ppl_code: 8,
        device_code: 0x0004,
        primary_label: "Right",
        secondary_label: "",
        alpha_label: "",
        pc_key: Some(egui::Key::ArrowRight),
    },
    KeyMapping {
        physical_id: 9,
        ppl_code: 9,
        device_code: 0x00B4,
        primary_label: "View",
        secondary_label: "Copy",
        alpha_label: "",
        pc_key: Some(egui::Key::F6),
    },
    KeyMapping {
        physical_id: 10,
        ppl_code: 10,
        device_code: 0x00B5,
        primary_label: "CAS",
        secondary_label: "Settings",
        alpha_label: "",
        pc_key: Some(egui::Key::F7),
    },
    KeyMapping {
        physical_id: 11,
        ppl_code: 11,
        device_code: 0x00B3,
        primary_label: "Num",
        secondary_label: "Setup",
        alpha_label: "",
        pc_key: Some(egui::Key::PageDown),
    },
    KeyMapping {
        physical_id: 12,
        ppl_code: 12,
        device_code: 0x0005,
        primary_label: "Down",
        secondary_label: "",
        alpha_label: "",
        pc_key: Some(egui::Key::ArrowDown),
    },
    KeyMapping {
        physical_id: 13,
        ppl_code: 13,
        device_code: 0x0093,
        primary_label: "Menu",
        secondary_label: "Paste",
        alpha_label: "",
        pc_key: Some(egui::Key::F9),
    },
    KeyMapping {
        physical_id: 14,
        ppl_code: 14,
        device_code: 0x0041,
        primary_label: "Vars",
        secondary_label: "Chars",
        alpha_label: "A",
        pc_key: None,
    },
    KeyMapping {
        physical_id: 15,
        ppl_code: 15,
        device_code: 0x0042,
        primary_label: "Toolbox",
        secondary_label: "Mem",
        alpha_label: "B",
        pc_key: None,
    },
    KeyMapping {
        physical_id: 16,
        ppl_code: 16,
        device_code: 0x0043,
        primary_label: "Templates",
        secondary_label: "Units",
        alpha_label: "C",
        pc_key: None,
    },
    KeyMapping {
        physical_id: 17,
        ppl_code: 17,
        device_code: 0x0044,
        primary_label: "x t θ n",
        secondary_label: "Define",
        alpha_label: "D",
        pc_key: None,
    },
    KeyMapping {
        physical_id: 18,
        ppl_code: 18,
        device_code: 0x0045,
        primary_label: "a b/c",
        secondary_label: "° ′ ″",
        alpha_label: "E",
        pc_key: None,
    },
    KeyMapping {
        physical_id: 19,
        ppl_code: 19,
        device_code: 0x000C,
        primary_label: "⌫",
        secondary_label: "Del",
        alpha_label: "",
        pc_key: Some(egui::Key::Backspace),
    },
    KeyMapping {
        physical_id: 20,
        ppl_code: 20,
        device_code: 0x0046,
        primary_label: "xʸ",
        secondary_label: "ʸ√",
        alpha_label: "F",
        pc_key: Some(egui::Key::F11),
    },
    KeyMapping {
        physical_id: 21,
        ppl_code: 21,
        device_code: 0x0047,
        primary_label: "SIN",
        secondary_label: "ASIN",
        alpha_label: "G",
        pc_key: Some(egui::Key::S),
    },
    KeyMapping {
        physical_id: 22,
        ppl_code: 22,
        device_code: 0x0048,
        primary_label: "COS",
        secondary_label: "ACOS",
        alpha_label: "H",
        pc_key: Some(egui::Key::C),
    },
    KeyMapping {
        physical_id: 23,
        ppl_code: 23,
        device_code: 0x0049,
        primary_label: "TAN",
        secondary_label: "ATAN",
        alpha_label: "I",
        pc_key: Some(egui::Key::T),
    },
    KeyMapping {
        physical_id: 24,
        ppl_code: 24,
        device_code: 0x004A,
        primary_label: "LN",
        secondary_label: "eˣ",
        alpha_label: "J",
        pc_key: Some(egui::Key::L),
    },
    KeyMapping {
        physical_id: 25,
        ppl_code: 25,
        device_code: 0x004B,
        primary_label: "LOG",
        secondary_label: "10ˣ",
        alpha_label: "K",
        pc_key: None,
    },
    KeyMapping {
        physical_id: 26,
        ppl_code: 26,
        device_code: 0x004C,
        primary_label: "x²",
        secondary_label: "√",
        alpha_label: "L",
        pc_key: None,
    },
    KeyMapping {
        physical_id: 27,
        ppl_code: 27,
        device_code: 0x004D,
        primary_label: "+/−",
        secondary_label: "|x|",
        alpha_label: "M",
        pc_key: None,
    },
    KeyMapping {
        physical_id: 28,
        ppl_code: 28,
        device_code: 0x004E,
        primary_label: "( )",
        secondary_label: "!",
        alpha_label: "N",
        pc_key: None,
    },
    KeyMapping {
        physical_id: 29,
        ppl_code: 29,
        device_code: 0x004F,
        primary_label: ",",
        secondary_label: "Eval",
        alpha_label: "O",
        pc_key: Some(egui::Key::Comma),
    },
    KeyMapping {
        physical_id: 30,
        ppl_code: 30,
        device_code: 0x000D,
        primary_label: "Enter",
        secondary_label: "≈",
        alpha_label: "",
        pc_key: Some(egui::Key::Enter),
    },
    KeyMapping {
        physical_id: 31,
        ppl_code: 31,
        device_code: 0x0050,
        primary_label: "EEX",
        secondary_label: "Sto ▸",
        alpha_label: "P",
        pc_key: Some(egui::Key::E),
    },
    KeyMapping {
        physical_id: 32,
        ppl_code: 32,
        device_code: 0x0051,
        primary_label: "7",
        secondary_label: "List",
        alpha_label: "Q",
        pc_key: Some(egui::Key::Num7),
    },
    KeyMapping {
        physical_id: 33,
        ppl_code: 33,
        device_code: 0x0052,
        primary_label: "8",
        secondary_label: "{ }",
        alpha_label: "R",
        pc_key: Some(egui::Key::Num8),
    },
    KeyMapping {
        physical_id: 34,
        ppl_code: 34,
        device_code: 0x0053,
        primary_label: "9",
        secondary_label: "! , ∞ , →",
        alpha_label: "S",
        pc_key: Some(egui::Key::Num9),
    },
    KeyMapping {
        physical_id: 35,
        ppl_code: 35,
        device_code: 0x0054,
        primary_label: "÷",
        secondary_label: "x⁻¹",
        alpha_label: "T",
        pc_key: Some(egui::Key::Slash),
    },
    KeyMapping {
        physical_id: 36,
        ppl_code: 36,
        device_code: 0x00B6,
        primary_label: "ALPHA",
        secondary_label: "alpha",
        alpha_label: "",
        pc_key: Some(egui::Key::Tab),
    },
    KeyMapping {
        physical_id: 37,
        ppl_code: 37,
        device_code: 0x0055,
        primary_label: "4",
        secondary_label: "Matrix",
        alpha_label: "U",
        pc_key: Some(egui::Key::Num4),
    },
    KeyMapping {
        physical_id: 38,
        ppl_code: 38,
        device_code: 0x0056,
        primary_label: "5",
        secondary_label: "[ ]",
        alpha_label: "V",
        pc_key: Some(egui::Key::Num5),
    },
    KeyMapping {
        physical_id: 39,
        ppl_code: 39,
        device_code: 0x0057,
        primary_label: "6",
        secondary_label: "≤, ≥, ≠",
        alpha_label: "W",
        pc_key: Some(egui::Key::Num6),
    },
    KeyMapping {
        physical_id: 40,
        ppl_code: 40,
        device_code: 0x0058,
        primary_label: "×",
        secondary_label: "∠",
        alpha_label: "X",
        pc_key: Some(egui::Key::X),
    },
    KeyMapping {
        physical_id: 41,
        ppl_code: 41,
        device_code: 0x008B,
        primary_label: "Shift",
        secondary_label: "",
        alpha_label: "",
        pc_key: None,
    },
    KeyMapping {
        physical_id: 42,
        ppl_code: 42,
        device_code: 0x0059,
        primary_label: "1",
        secondary_label: "Program",
        alpha_label: "Y",
        pc_key: Some(egui::Key::Num1),
    },
    KeyMapping {
        physical_id: 43,
        ppl_code: 43,
        device_code: 0x005A,
        primary_label: "2",
        secondary_label: "i",
        alpha_label: "Z",
        pc_key: Some(egui::Key::Num2),
    },
    KeyMapping {
        physical_id: 44,
        ppl_code: 44,
        device_code: 0x0033,
        primary_label: "3",
        secondary_label: "π",
        alpha_label: "#",
        pc_key: Some(egui::Key::Num3),
    },
    KeyMapping {
        physical_id: 45,
        ppl_code: 45,
        device_code: 0x00B7,
        primary_label: "−",
        secondary_label: "Base",
        alpha_label: ":",
        pc_key: Some(egui::Key::Minus),
    },
    KeyMapping {
        physical_id: 46,
        ppl_code: 46,
        device_code: 0x0083,
        primary_label: "On",
        secondary_label: "Off",
        alpha_label: "",
        pc_key: Some(egui::Key::F12),
    },
    KeyMapping {
        physical_id: 47,
        ppl_code: 47,
        device_code: 0x0030,
        primary_label: "0",
        secondary_label: "Notes",
        alpha_label: "\" ′′",
        pc_key: Some(egui::Key::Num0),
    },
    KeyMapping {
        physical_id: 48,
        ppl_code: 48,
        device_code: 0x00B8,
        primary_label: "•",
        secondary_label: "=",
        alpha_label: "",
        pc_key: Some(egui::Key::Period),
    },
    KeyMapping {
        physical_id: 49,
        ppl_code: 49,
        device_code: 0x0020,
        primary_label: "␣",
        secondary_label: "_",
        alpha_label: "",
        pc_key: Some(egui::Key::Space),
    },
    KeyMapping {
        physical_id: 50,
        ppl_code: 50,
        device_code: 0x00B9,
        primary_label: "+",
        secondary_label: "Ans",
        alpha_label: ";",
        pc_key: Some(egui::Key::Plus),
    },
];

/// Looks up key mapping by physical ID (0..=50).
#[inline]
pub fn lookup_by_physical(id: u8) -> Option<&'static KeyMapping> {
    KEY_MAPPINGS.get(id as usize)
}

/// Looks up key mapping by native PPL keycode (0..=50).
#[inline]
pub fn lookup_by_ppl_code(code: i32) -> Option<&'static KeyMapping> {
    if (0..=50).contains(&code) {
        KEY_MAPPINGS.get(code as usize)
    } else {
        None
    }
}

/// Looks up key mapping by ARM firmware device scan code.
pub fn lookup_by_device_code(code: u16) -> Option<&'static KeyMapping> {
    KEY_MAPPINGS.iter().find(|m| m.device_code == code)
}

/// Looks up key mapping by host PC key (egui Key), including navigation and operator aliases.
/// Only unmodified ([`Chord::Plain`]) bindings are considered.
pub fn lookup_by_pc_key(key: egui::Key) -> Option<&'static KeyMapping> {
    BINDINGS
        .iter()
        .find(|b| b.key == key && b.chord == Chord::Plain)
        .and_then(|b| lookup_by_ppl_code(b.code as i32))
}

/// Maps an egui key to an HP Prime keycode (0–50 grid).
#[inline]
pub fn egui_key_to_hp(key: egui::Key) -> Option<i64> {
    lookup_by_pc_key(key).map(|m| m.ppl_code as i64)
}

/// Platform enum adapters contain no calculator actions. Every shortcut's HP
/// code is selected by the same table used by the side emulator.
fn named_pc_key(named: &NamedKey) -> Option<egui::Key> {
    use egui::Key as P;
    Some(match named {
        NamedKey::Enter => P::Enter,
        NamedKey::Escape => P::Escape,
        NamedKey::Backspace => P::Backspace,
        NamedKey::Delete => P::Delete,
        NamedKey::ArrowUp => P::ArrowUp,
        NamedKey::ArrowDown => P::ArrowDown,
        NamedKey::ArrowLeft => P::ArrowLeft,
        NamedKey::ArrowRight => P::ArrowRight,
        NamedKey::Home => P::Home,
        NamedKey::End => P::End,
        NamedKey::PageUp => P::PageUp,
        NamedKey::PageDown => P::PageDown,
        NamedKey::Space => P::Space,
        NamedKey::Tab => P::Tab,
        NamedKey::F1 => P::F1,
        NamedKey::F2 => P::F2,
        NamedKey::F3 => P::F3,
        NamedKey::F4 => P::F4,
        NamedKey::F5 => P::F5,
        NamedKey::F6 => P::F6,
        NamedKey::F7 => P::F7,
        NamedKey::F8 => P::F8,
        NamedKey::F9 => P::F9,
        NamedKey::F10 => P::F10,
        NamedKey::F11 => P::F11,
        NamedKey::F12 => P::F12,
        // Host modifiers do not generate extra calculator key presses.
        // Calculator Alpha is Tab; calculator Shift is Shift+Tab.
        _ => return None,
    })
}
fn physical_pc_key(code: KeyCode) -> Option<egui::Key> {
    use egui::Key as P;
    Some(match code {
        KeyCode::Digit0 | KeyCode::Numpad0 => P::Num0,
        KeyCode::Digit1 | KeyCode::Numpad1 => P::Num1,
        KeyCode::Digit2 | KeyCode::Numpad2 => P::Num2,
        KeyCode::Digit3 | KeyCode::Numpad3 => P::Num3,
        KeyCode::Digit4 | KeyCode::Numpad4 => P::Num4,
        KeyCode::Digit5 | KeyCode::Numpad5 => P::Num5,
        KeyCode::Digit6 | KeyCode::Numpad6 => P::Num6,
        KeyCode::Digit7 | KeyCode::Numpad7 => P::Num7,
        KeyCode::Digit8 | KeyCode::Numpad8 => P::Num8,
        KeyCode::Digit9 | KeyCode::Numpad9 => P::Num9,
        KeyCode::Enter | KeyCode::NumpadEnter => P::Enter,
        KeyCode::Escape => P::Escape,
        KeyCode::Backspace | KeyCode::NumpadBackspace => P::Backspace,
        KeyCode::Delete => P::Delete,
        KeyCode::Space => P::Space,
        KeyCode::Tab => P::Tab,
        KeyCode::Home => P::Home,
        KeyCode::End => P::End,
        KeyCode::PageUp => P::PageUp,
        KeyCode::PageDown => P::PageDown,
        KeyCode::ArrowUp => P::ArrowUp,
        KeyCode::ArrowDown => P::ArrowDown,
        KeyCode::ArrowLeft => P::ArrowLeft,
        KeyCode::ArrowRight => P::ArrowRight,
        // Physical Equal retains the plus-key position fallback; a typed '='
        // still wins in map_winit_key's layout-aware character stage.
        KeyCode::NumpadAdd | KeyCode::Equal => P::Plus,
        KeyCode::NumpadSubtract | KeyCode::Minus => P::Minus,
        KeyCode::NumpadMultiply => P::X,
        KeyCode::NumpadDivide | KeyCode::Slash => P::Slash,
        KeyCode::Period | KeyCode::NumpadDecimal => P::Period,
        KeyCode::Comma | KeyCode::NumpadComma => P::Comma,
        KeyCode::NumpadEqual => P::Equals,
        KeyCode::KeyX => P::X,
        KeyCode::KeyS => P::S,
        KeyCode::KeyC => P::C,
        KeyCode::KeyT => P::T,
        KeyCode::KeyL => P::L,
        KeyCode::KeyE => P::E,
        KeyCode::F1 => P::F1,
        KeyCode::F2 => P::F2,
        KeyCode::F3 => P::F3,
        KeyCode::F4 => P::F4,
        KeyCode::F5 => P::F5,
        KeyCode::F6 => P::F6,
        KeyCode::F7 => P::F7,
        KeyCode::F8 => P::F8,
        KeyCode::F9 => P::F9,
        KeyCode::F10 => P::F10,
        KeyCode::F11 => P::F11,
        KeyCode::F12 => P::F12,
        _ => return None,
    })
}
/// HP key for a physical fallback position, using the central PC table.
fn map_physical(code: KeyCode) -> Option<i64> {
    physical_pc_key(code).and_then(egui_key_to_hp)
}

/// Whether the key is the emulator's break key, i.e. the calculator's
/// **On** key used to stop a running program: F12 (mapped to On), the
/// Pause/Break key, or Ctrl+C. A break interrupts the program instead of
/// being queued for `GETKEY`. Esc is *not* a break key: programs read it as
/// HP key 4 (`GETKEY == 4`) and dialogs use it to cancel.
pub fn is_break_key(logical: &Key, physical: PhysicalKey, ctrl: bool) -> bool {
    if matches!(logical, Key::Named(NamedKey::Pause | NamedKey::F12)) {
        return true;
    }
    match physical {
        PhysicalKey::Code(KeyCode::Pause | KeyCode::F12) => true,
        PhysicalKey::Code(KeyCode::KeyC) => ctrl,
        _ => ctrl && matches!(logical, Key::Character(c) if c.eq_ignore_ascii_case("c")),
    }
}

/// The printable character a key event typed (for INPUT edit fields).
pub fn typed_char(logical: &Key, text: Option<&str>) -> Option<char> {
    let s = match logical {
        Key::Named(NamedKey::Space) => " ",
        Key::Character(c) => c.as_str(),
        _ => text?,
    };
    let mut chars = s.chars();
    let c = chars.next()?;
    (chars.next().is_none() && !c.is_control()).then_some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_named_navigation_keys() {
        assert_eq!(
            map_winit_key(
                &Key::Named(NamedKey::ArrowUp),
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                None
            ),
            Some(KEY_UP)
        );
        assert_eq!(
            map_winit_key(
                &Key::Named(NamedKey::ArrowDown),
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                None
            ),
            Some(KEY_DOWN)
        );
        assert_eq!(
            map_winit_key(
                &Key::Named(NamedKey::ArrowLeft),
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                None
            ),
            Some(KEY_LEFT)
        );
        assert_eq!(
            map_winit_key(
                &Key::Named(NamedKey::ArrowRight),
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                None
            ),
            Some(KEY_RIGHT)
        );
        assert_eq!(
            map_winit_key(
                &Key::Named(NamedKey::Enter),
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                None
            ),
            Some(KEY_ENTER)
        );
        assert_eq!(
            map_winit_key(
                &Key::Named(NamedKey::Escape),
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                None
            ),
            Some(KEY_ESC)
        );
        assert_eq!(
            map_winit_key(
                &Key::Named(NamedKey::Backspace),
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                None
            ),
            Some(KEY_DEL)
        );
    }

    #[test]
    fn test_numeric_keys() {
        // Test all numbers 0-9 via KeyCode
        assert_eq!(
            map_winit_key(
                &Key::Unidentified(winit::keyboard::NativeKey::Unidentified),
                PhysicalKey::Code(KeyCode::Digit0),
                None
            ),
            Some(47)
        );
        assert_eq!(
            map_winit_key(
                &Key::Unidentified(winit::keyboard::NativeKey::Unidentified),
                PhysicalKey::Code(KeyCode::Digit1),
                None
            ),
            Some(42)
        );
        assert_eq!(
            map_winit_key(
                &Key::Unidentified(winit::keyboard::NativeKey::Unidentified),
                PhysicalKey::Code(KeyCode::Digit2),
                None
            ),
            Some(43)
        );
        assert_eq!(
            map_winit_key(
                &Key::Unidentified(winit::keyboard::NativeKey::Unidentified),
                PhysicalKey::Code(KeyCode::Digit3),
                None
            ),
            Some(44)
        );
        assert_eq!(
            map_winit_key(
                &Key::Unidentified(winit::keyboard::NativeKey::Unidentified),
                PhysicalKey::Code(KeyCode::Digit4),
                None
            ),
            Some(37)
        );
        assert_eq!(
            map_winit_key(
                &Key::Unidentified(winit::keyboard::NativeKey::Unidentified),
                PhysicalKey::Code(KeyCode::Digit5),
                None
            ),
            Some(38)
        );
        assert_eq!(
            map_winit_key(
                &Key::Unidentified(winit::keyboard::NativeKey::Unidentified),
                PhysicalKey::Code(KeyCode::Digit6),
                None
            ),
            Some(39)
        );
        assert_eq!(
            map_winit_key(
                &Key::Unidentified(winit::keyboard::NativeKey::Unidentified),
                PhysicalKey::Code(KeyCode::Digit7),
                None
            ),
            Some(32)
        );
        assert_eq!(
            map_winit_key(
                &Key::Unidentified(winit::keyboard::NativeKey::Unidentified),
                PhysicalKey::Code(KeyCode::Digit8),
                None
            ),
            Some(33)
        );
        assert_eq!(
            map_winit_key(
                &Key::Unidentified(winit::keyboard::NativeKey::Unidentified),
                PhysicalKey::Code(KeyCode::Digit9),
                None
            ),
            Some(34)
        );

        // Test Numpad digits
        assert_eq!(
            map_winit_key(
                &Key::Unidentified(winit::keyboard::NativeKey::Unidentified),
                PhysicalKey::Code(KeyCode::Numpad0),
                None
            ),
            Some(47)
        );
        assert_eq!(
            map_winit_key(
                &Key::Unidentified(winit::keyboard::NativeKey::Unidentified),
                PhysicalKey::Code(KeyCode::Numpad7),
                None
            ),
            Some(32)
        );
    }

    #[test]
    fn test_character_fallback() {
        assert_eq!(
            map_winit_key(
                &Key::Character("+".into()),
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                None
            ),
            Some(KEY_PLUS)
        );
        assert_eq!(
            map_winit_key(
                &Key::Character("-".into()),
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                None
            ),
            Some(KEY_MINUS)
        );
        assert_eq!(
            map_winit_key(
                &Key::Character("*".into()),
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                None
            ),
            Some(KEY_TIMES)
        );
        assert_eq!(
            map_winit_key(
                &Key::Character("/".into()),
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                None
            ),
            Some(KEY_DIV)
        );
        assert_eq!(
            map_winit_key(
                &Key::Character(".".into()),
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                None
            ),
            Some(KEY_DOT)
        );
        assert_eq!(
            map_winit_key(
                &Key::Character(",".into()),
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                None
            ),
            Some(KEY_COMMA)
        );
        assert_eq!(
            map_winit_key(
                &Key::Character("(".into()),
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                None
            ),
            Some(KEY_PAREN)
        );
        assert_eq!(
            map_winit_key(
                &Key::Character("^".into()),
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                None
            ),
            Some(KEY_POW)
        );
    }

    fn unid() -> PhysicalKey {
        PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified)
    }

    #[test]
    fn test_logical_character_beats_physical_key() {
        // US layout Shift+8 types `*`: that is HP ×, not HP 8.
        assert_eq!(
            map_winit_key(
                &Key::Character("*".into()),
                PhysicalKey::Code(KeyCode::Digit8),
                Some("*")
            ),
            Some(KEY_TIMES)
        );
        // Shift+= types `+`.
        assert_eq!(
            map_winit_key(
                &Key::Character("+".into()),
                PhysicalKey::Code(KeyCode::Equal),
                Some("+")
            ),
            Some(KEY_PLUS)
        );
        // Shift+9 types `(`.
        assert_eq!(
            map_winit_key(
                &Key::Character("(".into()),
                PhysicalKey::Code(KeyCode::Digit9),
                Some("(")
            ),
            Some(KEY_PAREN)
        );
        // Shift+6 types `^`.
        assert_eq!(
            map_winit_key(
                &Key::Character("^".into()),
                PhysicalKey::Code(KeyCode::Digit6),
                Some("^")
            ),
            Some(KEY_POW)
        );
    }

    #[test]
    fn test_physical_fallback_when_character_is_not_an_hp_key() {
        // AZERTY unshifted digit row types `&` on Digit1: still HP 1.
        assert_eq!(
            map_winit_key(
                &Key::Character("&".into()),
                PhysicalKey::Code(KeyCode::Digit1),
                Some("&")
            ),
            Some(KEY_1)
        );
        // Letter shortcuts come from the physical key.
        assert_eq!(
            map_winit_key(
                &Key::Character("s".into()),
                PhysicalKey::Code(KeyCode::KeyS),
                Some("s")
            ),
            Some(KEY_SIN)
        );
        // Unmapped letter: no HP key.
        assert_eq!(
            map_winit_key(
                &Key::Character("q".into()),
                PhysicalKey::Code(KeyCode::KeyQ),
                Some("q")
            ),
            None
        );
        // Event text is used when the logical key is unidentified.
        assert_eq!(
            map_winit_key(
                &Key::Unidentified(winit::keyboard::NativeKey::Unidentified),
                unid(),
                Some("7")
            ),
            Some(KEY_7)
        );
    }

    #[test]
    fn test_break_keys() {
        assert!(is_break_key(
            &Key::Named(NamedKey::F12),
            PhysicalKey::Code(KeyCode::F12),
            false
        ));
        assert!(is_break_key(
            &Key::Named(NamedKey::Pause),
            PhysicalKey::Code(KeyCode::Pause),
            false
        ));
        assert!(is_break_key(
            &Key::Character("c".into()),
            PhysicalKey::Code(KeyCode::KeyC),
            true
        ));
        assert!(is_break_key(&Key::Character("c".into()), unid(), true));
        // Plain `c` (COS) and Esc (HP key 4) are not break keys.
        assert!(!is_break_key(
            &Key::Character("c".into()),
            PhysicalKey::Code(KeyCode::KeyC),
            false
        ));
        assert!(!is_break_key(
            &Key::Named(NamedKey::Escape),
            PhysicalKey::Code(KeyCode::Escape),
            false
        ));
    }

    #[test]
    fn test_typed_char() {
        assert_eq!(
            typed_char(&Key::Character("a".into()), Some("a")),
            Some('a')
        );
        assert_eq!(typed_char(&Key::Named(NamedKey::Space), None), Some(' '));
        assert_eq!(
            typed_char(&Key::Named(NamedKey::Backspace), Some("\u{8}")),
            None
        );
        assert_eq!(typed_char(&Key::Named(NamedKey::Enter), Some("\r")), None);
        assert_eq!(typed_char(&Key::Named(NamedKey::ArrowUp), None), None);
    }

    #[test]
    fn test_key_names() {
        assert_eq!(hp_key_name(KEY_ENTER), Some("Enter"));
        assert_eq!(hp_key_name(KEY_ESC), Some("Esc"));
        assert_eq!(hp_key_name(KEY_UP), Some("Up"));
        assert_eq!(hp_key_name(KEY_0), Some("0"));
        assert_eq!(hp_key_name(KEY_7), Some("7"));
        assert_eq!(hp_key_name(KEY_PLUS), Some("+"));
        assert_eq!(hp_key_name(51), None);
        assert_eq!(hp_key_name(-1), None);
    }

    #[test]
    fn test_egui_key_to_hp() {
        use egui::Key;
        assert_eq!(egui_key_to_hp(Key::Num0), Some(KEY_0));
        assert_eq!(egui_key_to_hp(Key::Num9), Some(KEY_9));
        assert_eq!(egui_key_to_hp(Key::Plus), Some(KEY_PLUS));
        assert_eq!(egui_key_to_hp(Key::Minus), Some(KEY_MINUS));
        assert_eq!(egui_key_to_hp(Key::Slash), Some(KEY_DIV));
        assert_eq!(egui_key_to_hp(Key::Backspace), Some(KEY_DEL));
        assert_eq!(egui_key_to_hp(Key::Delete), Some(KEY_DEL));
        assert_eq!(egui_key_to_hp(Key::Space), Some(KEY_ANS));
        assert_eq!(egui_key_to_hp(Key::Tab), Some(KEY_ALPHA));
        assert_eq!(egui_key_to_hp(Key::Enter), Some(KEY_ENTER));
        assert_eq!(egui_key_to_hp(Key::Escape), Some(KEY_ESC));
        assert_eq!(egui_key_to_hp(Key::X), Some(KEY_TIMES));
        assert_eq!(egui_key_to_hp(Key::S), Some(KEY_SIN));
        assert_eq!(egui_key_to_hp(Key::F12), Some(KEY_ON));
    }

    #[test]
    fn test_unified_key_mapping_matrix() {
        use std::collections::HashSet;

        assert_eq!(KEY_MAPPINGS.len(), 51);
        let mut device_codes = HashSet::new();

        for (idx, mapping) in KEY_MAPPINGS.iter().enumerate() {
            assert_eq!(mapping.physical_id as usize, idx);
            assert_eq!(mapping.ppl_code, idx as i32);
            assert!(!mapping.primary_label.is_empty());
            assert!(
                device_codes.insert(mapping.device_code),
                "Duplicate device code {:#06X} at key {}",
                mapping.device_code,
                idx
            );

            // Lookup by physical
            let by_phys = lookup_by_physical(idx as u8).expect("lookup_by_physical");
            assert_eq!(by_phys.physical_id, idx as u8);
            assert_eq!(by_phys.ppl_code, idx as i32);

            // Lookup by PPL code
            let by_ppl = lookup_by_ppl_code(idx as i32).expect("lookup_by_ppl_code");
            assert_eq!(by_ppl.physical_id, idx as u8);

            // Lookup by device code
            let by_dev = lookup_by_device_code(mapping.device_code).expect("lookup_by_device_code");
            assert_eq!(by_dev.physical_id, idx as u8);

            // If pc_key is present, lookup_by_pc_key must return this mapping (or canonical alias)
            if let Some(pc_k) = mapping.pc_key {
                let by_pc = lookup_by_pc_key(pc_k).expect("lookup_by_pc_key");
                assert_eq!(by_pc.ppl_code, idx as i32);
            }
        }

        // Out of range lookups
        assert!(lookup_by_physical(51).is_none());
        assert!(lookup_by_physical(255).is_none());
        assert!(lookup_by_ppl_code(-1).is_none());
        assert!(lookup_by_ppl_code(51).is_none());
        assert!(lookup_by_device_code(0xFFFF).is_none());

        // Function keys match official HP skin
        assert_eq!(lookup_by_pc_key(egui::Key::F1).unwrap().ppl_code, 0); // Apps
        assert_eq!(lookup_by_pc_key(egui::Key::F2).unwrap().ppl_code, 1); // Symb
        assert_eq!(lookup_by_pc_key(egui::Key::F3).unwrap().ppl_code, 3); // Help
        assert_eq!(lookup_by_pc_key(egui::Key::F4).unwrap().ppl_code, 5); // Home
        assert_eq!(lookup_by_pc_key(egui::Key::F5).unwrap().ppl_code, 6); // Plot
        assert_eq!(lookup_by_pc_key(egui::Key::F6).unwrap().ppl_code, 9); // View
        assert_eq!(lookup_by_pc_key(egui::Key::F7).unwrap().ppl_code, 10); // CAS
        assert_eq!(lookup_by_pc_key(egui::Key::F8).unwrap().ppl_code, 11); // Num
        assert_eq!(lookup_by_pc_key(egui::Key::F9).unwrap().ppl_code, 13); // Menu
        assert_eq!(lookup_by_pc_key(egui::Key::Tab).unwrap().ppl_code, 36); // ALPHA
    }
    #[test]
    fn standalone_named_and_physical_shortcuts_match_central_pc_table() {
        use egui::Key as P;
        let aliases = [
            (NamedKey::Enter, KeyCode::Enter, P::Enter),
            (NamedKey::Escape, KeyCode::Escape, P::Escape),
            (NamedKey::Backspace, KeyCode::Backspace, P::Backspace),
            (NamedKey::Delete, KeyCode::Delete, P::Delete),
            (NamedKey::ArrowUp, KeyCode::ArrowUp, P::ArrowUp),
            (NamedKey::ArrowDown, KeyCode::ArrowDown, P::ArrowDown),
            (NamedKey::ArrowLeft, KeyCode::ArrowLeft, P::ArrowLeft),
            (NamedKey::ArrowRight, KeyCode::ArrowRight, P::ArrowRight),
            (NamedKey::Home, KeyCode::Home, P::Home),
            (NamedKey::End, KeyCode::End, P::End),
            (NamedKey::PageUp, KeyCode::PageUp, P::PageUp),
            (NamedKey::PageDown, KeyCode::PageDown, P::PageDown),
            (NamedKey::Space, KeyCode::Space, P::Space),
            (NamedKey::Tab, KeyCode::Tab, P::Tab),
            (NamedKey::F1, KeyCode::F1, P::F1),
            (NamedKey::F2, KeyCode::F2, P::F2),
            (NamedKey::F3, KeyCode::F3, P::F3),
            (NamedKey::F4, KeyCode::F4, P::F4),
            (NamedKey::F5, KeyCode::F5, P::F5),
            (NamedKey::F6, KeyCode::F6, P::F6),
            (NamedKey::F7, KeyCode::F7, P::F7),
            (NamedKey::F8, KeyCode::F8, P::F8),
            (NamedKey::F9, KeyCode::F9, P::F9),
            (NamedKey::F10, KeyCode::F10, P::F10),
            (NamedKey::F11, KeyCode::F11, P::F11),
            (NamedKey::F12, KeyCode::F12, P::F12),
        ];
        for (named, physical, pc) in aliases {
            let expected = lookup_by_pc_key(pc).map(|key| i64::from(key.ppl_code));
            assert_eq!(
                map_winit_key(&Key::Named(named), unid(), None),
                expected,
                "{pc:?} logical"
            );
            assert_eq!(
                map_winit_key(
                    &Key::Unidentified(winit::keyboard::NativeKey::Unidentified),
                    PhysicalKey::Code(physical),
                    None
                ),
                expected,
                "{pc:?} physical"
            );
        }
        for (physical, pc) in [
            (KeyCode::Digit0, P::Num0),
            (KeyCode::Digit1, P::Num1),
            (KeyCode::Digit2, P::Num2),
            (KeyCode::Digit3, P::Num3),
            (KeyCode::Digit4, P::Num4),
            (KeyCode::Digit5, P::Num5),
            (KeyCode::Digit6, P::Num6),
            (KeyCode::Digit7, P::Num7),
            (KeyCode::Digit8, P::Num8),
            (KeyCode::Digit9, P::Num9),
            (KeyCode::Numpad0, P::Num0),
            (KeyCode::Numpad1, P::Num1),
            (KeyCode::Numpad2, P::Num2),
            (KeyCode::Numpad3, P::Num3),
            (KeyCode::Numpad4, P::Num4),
            (KeyCode::Numpad5, P::Num5),
            (KeyCode::Numpad6, P::Num6),
            (KeyCode::Numpad7, P::Num7),
            (KeyCode::Numpad8, P::Num8),
            (KeyCode::Numpad9, P::Num9),
            (KeyCode::NumpadEnter, P::Enter),
            (KeyCode::NumpadBackspace, P::Backspace),
            (KeyCode::NumpadComma, P::Comma),
            (KeyCode::NumpadEqual, P::Equals),
            (KeyCode::NumpadAdd, P::Plus),
            (KeyCode::Equal, P::Plus),
            (KeyCode::Minus, P::Minus),
            (KeyCode::NumpadSubtract, P::Minus),
            (KeyCode::NumpadMultiply, P::X),
            (KeyCode::NumpadDivide, P::Slash),
            (KeyCode::Slash, P::Slash),
            (KeyCode::Period, P::Period),
            (KeyCode::NumpadDecimal, P::Period),
            (KeyCode::Comma, P::Comma),
            (KeyCode::KeyS, P::S),
            (KeyCode::KeyC, P::C),
            (KeyCode::KeyT, P::T),
            (KeyCode::KeyL, P::L),
            (KeyCode::KeyE, P::E),
            (KeyCode::KeyX, P::X),
        ] {
            assert_eq!(map_physical(physical), egui_key_to_hp(pc), "{physical:?}");
        }
        for named in [NamedKey::Shift, NamedKey::Control, NamedKey::Alt] {
            assert_eq!(
                map_winit_key(&Key::Named(named), unid(), None),
                None,
                "host modifiers must not emit stray calculator keys"
            );
        }
    }
    #[test]
    fn every_calculator_key_is_reachable_from_the_pc_keyboard() {
        for code in 0..=50 {
            let typed = typed_label(code).is_some();
            let bound = BINDINGS
                .iter()
                .any(|b| b.code == code && (b.chord != Chord::Plain || !types_text(b.key)));
            assert!(typed || bound, "{:?} has no PC key", hp_key_name(code));
            let label = pc_key_label(code).unwrap();
            assert!(
                label.chars().count() <= 5,
                "{code}: legend {label:?} too long"
            );
        }
    }

    #[test]
    fn no_chord_is_bound_twice() {
        let mut seen = std::collections::HashSet::new();
        for b in BINDINGS {
            assert!(
                seen.insert((b.key, b.chord)),
                "{:?} {:?} bound twice",
                b.key,
                b.chord
            );
        }
    }

    #[test]
    fn application_commands_never_reach_the_calculator() {
        use egui::Key as K;
        // ⌘ on macOS, Ctrl elsewhere: the IDE's own shortcuts.
        for key in [
            K::N,
            K::O,
            K::S,
            K::W,
            K::B,
            K::K,
            K::J,
            K::F,
            K::H,
            K::G,
            K::U,
            K::C,
            K::V,
            K::Z,
        ] {
            assert_eq!(binding_for(key, egui::Modifiers::COMMAND), None, "{key:?}");
        }
    }

    #[test]
    fn chords_shift_and_text_resolve_as_documented() {
        let chord = if cfg!(target_os = "macos") {
            egui::Modifiers::CTRL
        } else {
            egui::Modifiers::ALT
        };
        let press = |key, mods| binding_for(key, mods);
        assert_eq!(
            press(egui::Key::S, chord),
            Some(CalcPress {
                code: KEY_SYMB,
                with_shift: false
            })
        );
        assert_eq!(
            press(egui::Key::S, chord | egui::Modifiers::SHIFT),
            Some(CalcPress {
                code: KEY_SYMB,
                with_shift: true
            })
        );
        // Printable keys are text unless chorded.
        assert_eq!(press(egui::Key::S, egui::Modifiers::NONE), None);
        assert_eq!(press(egui::Key::Num7, egui::Modifiers::NONE), None);
        assert_eq!(text_key_fallback(egui::Key::Num7), Some(KEY_7));
        // Tab is Alpha; Shift+Tab is the calculator's Shift, not Shift+Alpha.
        assert_eq!(
            press(egui::Key::Tab, egui::Modifiers::NONE),
            Some(CalcPress {
                code: KEY_ALPHA,
                with_shift: false
            })
        );
        assert_eq!(
            press(egui::Key::Tab, egui::Modifiers::SHIFT),
            Some(CalcPress {
                code: KEY_SHIFT,
                with_shift: false
            })
        );
        // Desktop Shift with a named calculator key is a Shift shortcut.
        assert_eq!(
            press(egui::Key::Home, egui::Modifiers::SHIFT),
            Some(CalcPress {
                code: KEY_HOME,
                with_shift: true
            })
        );
        // On macOS ⌥ types characters and is never the chord modifier.
        if cfg!(target_os = "macos") {
            assert!(!mod_held(&egui::Modifiers::ALT));
            assert!(mod_held(&egui::Modifiers::CTRL));
        }
    }

    #[test]
    fn releases_follow_the_key_that_was_pressed() {
        let mut tracker = PcKeyTracker::default();
        tracker.press(egui::Key::S, KEY_SYMB);
        // The chord modifier was released first: the release still finds Symb.
        assert_eq!(tracker.release(egui::Key::S), Some(KEY_SYMB));
        assert_eq!(tracker.release(egui::Key::S), None);
        assert!(tracker.is_empty());
    }
}

#[cfg(test)]
mod shared_firmware_key_mapping_tests {
    #[test]
    fn physical_scan_codes_agree_with_headless_session() {
        for mapping in super::KEY_MAPPINGS {
            assert_eq!(
                ppl_engine::session::PHYSICAL_DEVICE_CODES[mapping.physical_id as usize],
                mapping.device_code
            );
        }
    }
}
