//! Code-drawn HP Prime G1 skin: housing, keys, navigation pad and LCD glass.
//!
//! Everything is painted procedurally in the 381×797 reference space of
//! [`super::calculator::DEVICE_SIZE`]; no bitmap or proprietary artwork is
//! used. Geometry and hit-testing stay in `keypad.rs`; this module only paints.
pub mod dpad;
pub mod housing;
pub mod key;
pub mod lcd;
pub mod material;

use egui::{Color32, FontFamily, FontId, Pos2, Rect, Vec2};

/// How much of the LCD's physical character the skin reproduces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum LcdLook {
    /// Raw pixels, nothing over them.
    Off,
    /// Glass sheen and a bezel shadow at the edges.
    #[default]
    Subtle,
    /// Adds the pixel grid (when each LCD pixel spans ≥3 physical pixels).
    Realistic,
}

impl LcdLook {
    pub const ALL: [(LcdLook, &'static str); 3] = [
        (LcdLook::Off, "Plain pixels"),
        (LcdLook::Subtle, "Glass"),
        (LcdLook::Realistic, "Glass and pixel grid"),
    ];
}

/// Persisted appearance preferences for the calculator.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SkinPrefs {
    pub lcd_look: LcdLook,
    /// Show the HP badge and product name on the housing.
    pub branding: bool,
    /// Animate key travel on press.
    pub key_travel: bool,
    /// Print the PC keyboard binding on each calculator key.
    pub show_pc_keys: bool,
}

impl Default for SkinPrefs {
    fn default() -> Self {
        Self {
            lcd_look: LcdLook::Subtle,
            branding: true,
            key_travel: true,
            show_pc_keys: false,
        }
    }
}

/// Maps reference-space coordinates onto the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub origin: Pos2,
    pub scale: f32,
}

impl Frame {
    pub fn at(&self, x: f32, y: f32) -> Pos2 {
        self.origin + Vec2::new(x, y) * self.scale
    }
    pub fn rect(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(self.at(x0, y0), self.at(x1, y1))
    }
    /// A reference-space length in points.
    pub fn s(&self, v: f32) -> f32 {
        v * self.scale
    }
}

/// The LCD's position in the reference device.
pub const LCD_ORIGIN: Vec2 = Vec2::new(28.0, 58.0);
pub const LCD_SIZE: Vec2 = Vec2::new(320.0, 240.0);

/// Font families registered by [`crate::theme::font_definitions`]: a
/// condensed bold for key legends and a condensed regular for small print.
pub const LEGEND_BOLD: &str = "calc-legend-bold";
pub const LEGEND_REGULAR: &str = "calc-legend";

/// Legend font families resolved once per paint pass, falling back to the
/// proportional family when the context was created without the IDE's font
/// definitions (as in tests).
#[derive(Debug, Clone)]
pub struct LegendFonts {
    bold: FontFamily,
    regular: FontFamily,
}

impl LegendFonts {
    pub fn of(ctx: &egui::Context) -> Self {
        let families = ctx.fonts(|f| f.families());
        let pick = |name: &str| {
            let family = FontFamily::Name(name.into());
            if families.contains(&family) {
                family
            } else {
                FontFamily::Proportional
            }
        };
        Self {
            bold: pick(LEGEND_BOLD),
            regular: pick(LEGEND_REGULAR),
        }
    }
    pub fn bold(&self, size: f32) -> FontId {
        FontId::new(size.max(1.0), self.bold.clone())
    }
    pub fn regular(&self, size: f32) -> FontId {
        FontId::new(size.max(1.0), self.regular.clone())
    }
}

/// The skin's colours, taken from the G1's materials.
pub mod palette {
    use egui::Color32;
    pub const SHELL_TOP: Color32 = Color32::from_rgb(58, 61, 66);
    pub const SHELL_BOTTOM: Color32 = Color32::from_rgb(24, 25, 28);
    pub const TRIM_LIGHT: Color32 = Color32::from_rgb(214, 217, 222);
    pub const TRIM_MID: Color32 = Color32::from_rgb(156, 160, 166);
    pub const TRIM_DARK: Color32 = Color32::from_rgb(96, 99, 104);
    pub const FACE_TOP: Color32 = Color32::from_rgb(26, 27, 30);
    pub const FACE_BOTTOM: Color32 = Color32::from_rgb(8, 8, 9);
    pub const BANK_TOP: Color32 = Color32::from_rgb(214, 216, 219);
    pub const BANK_BOTTOM: Color32 = Color32::from_rgb(176, 179, 184);
    pub const GLASS: Color32 = Color32::from_rgb(12, 13, 15);
    /// Charcoal function keys of the upper face.
    pub const DARK_KEY_TOP: Color32 = Color32::from_rgb(78, 81, 87);
    pub const DARK_KEY_BOTTOM: Color32 = Color32::from_rgb(40, 42, 46);
    pub const DARK_KEY_SKIRT: Color32 = Color32::from_rgb(14, 15, 16);
    pub const DARK_KEY_TEXT: Color32 = Color32::from_rgb(246, 246, 246);
    /// Pearl keys of the lower bank.
    pub const LIGHT_KEY_TOP: Color32 = Color32::from_rgb(253, 253, 253);
    pub const LIGHT_KEY_BOTTOM: Color32 = Color32::from_rgb(222, 223, 226);
    pub const LIGHT_KEY_SKIRT: Color32 = Color32::from_rgb(140, 143, 148);
    pub const LIGHT_KEY_TEXT: Color32 = Color32::from_rgb(24, 24, 26);
    /// Shifted legends: light blue on dark keys, cobalt on light keys.
    pub const SHIFT_ON_DARK: Color32 = Color32::from_rgb(86, 178, 232);
    pub const SHIFT_ON_LIGHT: Color32 = Color32::from_rgb(0, 82, 170);
    pub const ALPHA_LEGEND: Color32 = Color32::from_rgb(226, 96, 12);
    pub const SHIFT_KEY: Color32 = Color32::from_rgb(0, 92, 186);
    pub const ALPHA_KEY: Color32 = Color32::from_rgb(242, 112, 16);
    pub const DPAD_TOP: Color32 = Color32::from_rgb(70, 73, 79);
    pub const DPAD_BOTTOM: Color32 = Color32::from_rgb(26, 27, 30);
    pub const DPAD_RIM: Color32 = Color32::from_rgb(6, 6, 7);
    pub const ARROW: Color32 = Color32::from_rgb(196, 199, 204);
    pub const ARROW_ACTIVE: Color32 = Color32::WHITE;
    pub const SHADOW: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 150);
}

/// A colour with its alpha scaled (premultiplied).
pub fn faded(c: Color32, alpha: f32) -> Color32 {
    c.gamma_multiply(alpha.clamp(0.0, 1.0))
}
