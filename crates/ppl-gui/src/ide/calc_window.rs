//! The calculator in a window of its own: borderless and transparent around
//! the drawn body, moved by dragging the housing, with zoom presets and an
//! optional always-on-top level.
//!
//! `ppl calc` opens it as the main window; in `ppl gui`, Detach moves the
//! docked calculator into it. Either way it is an egui immediate viewport
//! (or the root viewport) of the same app, sharing all calculator state.
use super::{calculator::DEVICE_SIZE, keypad::KEYS, skin};
use egui::{Pos2, Rect, Vec2};

/// Viewport id of the detached calculator window (`ppl gui`).
pub fn viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("hp-prime-calculator-window")
}

/// Viewport id of the IDE window opened from `ppl calc`.
pub fn ide_viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("hp-prime-ide-window")
}

/// Room around the body for its drawn drop shadow, in reference units.
pub const MARGIN: f32 = 14.0;

/// Zoom presets: points per reference unit (100% = 381 × 797 pt body).
pub const ZOOMS: [(f32, &str); 6] = [
    (0.5, "50%"),
    (0.75, "75%"),
    (1.0, "100%"),
    (1.25, "125%"),
    (1.5, "150%"),
    (2.0, "200%"),
];

const MIN_ZOOM: f32 = 0.35;
const MAX_ZOOM: f32 = 3.0;

/// Remembered calculator window settings.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CalcWindowPrefs {
    /// Requested zoom; shown smaller when the monitor is too small.
    pub zoom: f32,
    pub on_top: bool,
    /// Outer position of the window, in points.
    pub position: Option<[f32; 2]>,
    /// `ppl gui`: the calculator is in its own window instead of the dock.
    pub detached: bool,
}

impl Default for CalcWindowPrefs {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            on_top: false,
            position: None,
            detached: false,
        }
    }
}

/// Inner window size for a zoom.
pub fn window_size(zoom: f32) -> Vec2 {
    (DEVICE_SIZE + Vec2::splat(2.0 * MARGIN)) * zoom
}

/// The largest zoom that fits a monitor (with room for the menu bar/dock).
pub fn max_zoom(monitor: Option<Vec2>) -> f32 {
    let Some(m) = monitor.filter(|m| m.x > 0.0 && m.y > 0.0) else {
        return MAX_ZOOM;
    };
    let full = window_size(1.0);
    ((m.x * 0.95) / full.x)
        .min((m.y * 0.90) / full.y)
        .clamp(MIN_ZOOM, MAX_ZOOM)
}

/// The zoom actually shown: the requested one, reduced to fit the monitor.
pub fn fitted_zoom(zoom: f32, monitor: Option<Vec2>) -> f32 {
    let zoom = if zoom.is_finite() { zoom } else { 1.0 };
    zoom.clamp(MIN_ZOOM, MAX_ZOOM).min(max_zoom(monitor))
}

/// Whether a preset fits the monitor unreduced.
pub fn preset_fits(zoom: f32, monitor: Option<Vec2>) -> bool {
    zoom <= max_zoom(monitor) + 1e-3
}

/// The next preset above or below `zoom` (for ⌘+ / ⌘−), limited to presets
/// that fit; `None` at either end.
pub fn step_zoom(zoom: f32, up: bool, monitor: Option<Vec2>) -> Option<f32> {
    let fits = ZOOMS
        .iter()
        .map(|(z, _)| *z)
        .filter(|z| preset_fits(*z, monitor));
    if up {
        fits.filter(|z| *z > zoom + 1e-3).reduce(f32::min)
    } else {
        fits.filter(|z| *z < zoom - 1e-3).reduce(f32::max)
    }
}

/// A remembered position, unless it is clearly off every screen. Only the
/// current monitor's size is known, so displays beside or above it are
/// allowed; macOS and Windows pull a window back from beyond them anyway.
pub fn restore_position(position: Option<[f32; 2]>, monitor: Option<Vec2>) -> Option<Pos2> {
    let [x, y] = position?;
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    if let Some(m) = monitor.filter(|m| m.x > 0.0 && m.y > 0.0) {
        let keep = 80.0;
        if x < -2.0 * m.x || x > 3.0 * m.x - keep || y < -m.y || y > 2.0 * m.y - keep {
            return None;
        }
    }
    Some(Pos2::new(x, y))
}

/// Where the body sits in a calculator window of `window` size.
pub fn device_frame(window: Rect, pixels_per_point: f32) -> skin::Frame {
    let room = DEVICE_SIZE + Vec2::splat(2.0 * MARGIN);
    let natural = (window.width() / room.x)
        .min(window.height() / room.y)
        .max(0.0);
    let scale = skin::lcd::snap_scale(natural, pixels_per_point);
    let origin = skin::lcd::round_to_pixels(
        window.center() - DEVICE_SIZE * scale / 2.0,
        pixels_per_point,
    );
    skin::Frame { origin, scale }
}

/// Whether a point is bare housing (it moves the window), not a key, the
/// D-pad or the LCD.
pub fn is_housing(pos: Pos2, f: skin::Frame) -> bool {
    let body = f.rect(0.0, 0.0, DEVICE_SIZE.x, DEVICE_SIZE.y);
    if !body.contains(pos) {
        return false;
    }
    let lcd = Rect::from_min_size(
        f.at(skin::LCD_ORIGIN.x, skin::LCD_ORIGIN.y),
        skin::LCD_SIZE * f.scale,
    );
    if lcd.contains(pos) {
        return false;
    }
    if (pos - skin::dpad::center(f)).length() <= skin::dpad::RIM_RADIUS * f.scale {
        return false;
    }
    !KEYS.iter().any(|k| k.rect(f.origin, f.scale).contains(pos))
}

/// The window controls shown while the pointer is over the window: menu and
/// close, in the top bezel left of the HP badge (reference coordinates).
/// Where the host's notice sits on the housing: above the glass, left of
/// the window buttons, outside the LCD (device units: left, top, right, bottom).
pub const NOTICE: [f32; 4] = [22.0, 8.0, 280.0, 40.0];
pub const MENU_BUTTON: Pos2 = Pos2::new(292.0, 27.0);
pub const CLOSE_BUTTON: Pos2 = Pos2::new(314.0, 27.0);
pub const BUTTON_RADIUS: f32 = 7.5;

/// Builder for the window, without a position (set once when it opens).
pub fn builder(on_top: bool, zoom: f32) -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_title("HP Prime")
        .with_app_id("hp-prime-calculator")
        .with_inner_size(window_size(zoom))
        .with_decorations(false)
        .with_transparent(true)
        .with_has_shadow(false)
        .with_resizable(false)
        .with_window_level(if on_top {
            egui::WindowLevel::AlwaysOnTop
        } else {
            egui::WindowLevel::Normal
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_never_exceeds_the_monitor() {
        let small = Some(Vec2::new(1100.0, 704.0));
        let z = fitted_zoom(1.0, small);
        assert!(window_size(z).y <= 704.0 * 0.9 + 0.01);
        assert!(z < 1.0);
        // A large monitor keeps the request.
        assert_eq!(fitted_zoom(1.5, Some(Vec2::new(2560.0, 1440.0))), 1.5);
        // Unknown monitor: only the absolute limits apply.
        assert_eq!(fitted_zoom(9.0, None), MAX_ZOOM);
        assert_eq!(fitted_zoom(f32::NAN, None), 1.0);
        assert!(preset_fits(0.75, small) && !preset_fits(1.0, small));
    }

    #[test]
    fn zoom_steps_walk_the_fitting_presets() {
        let big = Some(Vec2::new(2560.0, 1600.0));
        assert_eq!(step_zoom(1.0, true, big), Some(1.25));
        assert_eq!(step_zoom(1.0, false, big), Some(0.75));
        assert_eq!(step_zoom(0.5, false, big), None);
        let small = Some(Vec2::new(1100.0, 704.0));
        assert_eq!(step_zoom(0.75, true, small), None);
        // From a fitted, non-preset zoom, down goes to the next preset.
        assert_eq!(step_zoom(0.8, false, small), Some(0.75));
    }

    #[test]
    fn positions_far_off_screen_are_dropped() {
        let m = Some(Vec2::new(1440.0, 900.0));
        assert_eq!(
            restore_position(Some([100.0, 80.0]), m),
            Some(Pos2::new(100.0, 80.0))
        );
        // A second display to the left or right is plausible.
        assert!(restore_position(Some([-1200.0, 50.0]), m).is_some());
        assert!(restore_position(Some([2000.0, 50.0]), m).is_some());
        assert_eq!(restore_position(Some([9000.0, 50.0]), m), None);
        assert_eq!(restore_position(Some([f32::NAN, 0.0]), m), None);
        assert_eq!(restore_position(None, m), None);
    }

    #[test]
    fn only_bare_housing_moves_the_window() {
        let window = Rect::from_min_size(Pos2::ZERO, window_size(1.0));
        let f = device_frame(window, 2.0);
        assert!((f.scale - 1.0).abs() < 1e-6);
        // Top bezel, beside the branding: housing.
        assert!(is_housing(f.at(200.0, 20.0), f));
        // Between the D-pad and the keys: housing.
        assert!(is_housing(f.at(140.0, 400.0), f));
        // LCD, keys and the D-pad are not.
        assert!(!is_housing(f.at(180.0, 170.0), f));
        assert!(!is_housing(f.at(187.0, 367.0), f));
        for key in &KEYS {
            assert!(!is_housing(key.rect(f.origin, f.scale).center(), f));
        }
        // Outside the body (the shadow margin) is not.
        assert!(!is_housing(Pos2::new(2.0, 2.0), f));
    }

    #[test]
    fn the_body_fills_the_window_inside_its_margin() {
        for zoom in [0.5, 0.75, 1.0, 1.5] {
            for ppp in [1.0, 2.0] {
                let window = Rect::from_min_size(Pos2::ZERO, window_size(zoom));
                let f = device_frame(window, ppp);
                let body = f.rect(0.0, 0.0, DEVICE_SIZE.x, DEVICE_SIZE.y);
                assert!(window.contains_rect(body), "{zoom} {ppp}");
                assert!(f.scale >= zoom * 0.9 - 1e-4);
            }
        }
    }

    #[test]
    fn window_controls_sit_on_bare_bezel() {
        let window = Rect::from_min_size(Pos2::ZERO, window_size(1.0));
        let f = device_frame(window, 1.0);
        for c in [MENU_BUTTON, CLOSE_BUTTON] {
            assert!(is_housing(f.at(c.x, c.y), f));
        }
    }
}
