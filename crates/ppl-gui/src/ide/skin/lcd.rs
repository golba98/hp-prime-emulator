//! LCD crispness (whole-pixel scaling) and the glass drawn over the panel.
use super::{LcdLook, material};
use egui::{Color32, Painter, Pos2, Rect, Stroke, Vec2};

/// Largest size reduction accepted to land the LCD on whole physical pixels.
pub const MAX_SNAP_LOSS: f32 = 0.10;

/// Physical pixels each LCD pixel spans at a device `scale`.
pub fn physical_per_lcd_pixel(scale: f32, pixels_per_point: f32) -> f32 {
    scale * pixels_per_point
}

/// Shrinks a device scale (≤10%) so each LCD pixel spans a whole number of
/// physical pixels; returns `scale` unchanged when that would cost more.
pub fn snap_scale(scale: f32, pixels_per_point: f32) -> f32 {
    if scale <= 0.0 || pixels_per_point <= 0.0 {
        return scale;
    }
    let k = physical_per_lcd_pixel(scale, pixels_per_point);
    let whole = k.floor();
    if whole >= 1.0 && whole / k >= 1.0 - MAX_SNAP_LOSS {
        whole / pixels_per_point
    } else {
        scale
    }
}

/// Whether the LCD pixels land on whole physical pixels at this scale.
pub fn is_whole(scale: f32, pixels_per_point: f32) -> bool {
    let k = physical_per_lcd_pixel(scale, pixels_per_point);
    k >= 1.0 && (k - k.round()).abs() < 1e-3
}

/// Rounds a point to the physical pixel grid.
pub fn round_to_pixels(p: Pos2, pixels_per_point: f32) -> Pos2 {
    if pixels_per_point <= 0.0 {
        return p;
    }
    Pos2::new(
        (p.x * pixels_per_point).round() / pixels_per_point,
        (p.y * pixels_per_point).round() / pixels_per_point,
    )
}

/// Paints the glass over the LCD image. Never used for captures.
pub fn paint_glass(painter: &Painter, lcd: Rect, look: LcdLook, pixels_per_point: f32) {
    if look == LcdLook::Off || !lcd.is_positive() {
        return;
    }
    let edge = (lcd.height() * 0.035).max(1.0);
    // Inner shadow where the panel meets the bezel.
    material::vertical_gradient(
        painter,
        Rect::from_min_size(lcd.min, Vec2::new(lcd.width(), edge)),
        0.0,
        &[
            (0.0, Color32::from_black_alpha(70)),
            (1.0, Color32::TRANSPARENT),
        ],
    );
    material::vertical_gradient(
        painter,
        Rect::from_min_max(Pos2::new(lcd.left(), lcd.bottom() - edge * 0.6), lcd.max),
        0.0,
        &[
            (0.0, Color32::TRANSPARENT),
            (1.0, Color32::from_black_alpha(36)),
        ],
    );
    for (x0, x1, from, to) in [
        (lcd.left(), lcd.left() + edge * 0.6, 44u8, 0u8),
        (lcd.right() - edge * 0.6, lcd.right(), 0, 44),
    ] {
        let strip = Rect::from_min_max(Pos2::new(x0, lcd.top()), Pos2::new(x1, lcd.bottom()));
        material::horizontal_gradient(
            painter,
            strip,
            &[
                (0.0, Color32::from_black_alpha(from)),
                (1.0, Color32::from_black_alpha(to)),
            ],
        );
    }
    // A faint reflection fading out from the upper-left corner: no hard edge.
    material::sheen(
        painter,
        [
            lcd.left_top(),
            lcd.left_top() + Vec2::new(lcd.width() * 0.7, 0.0),
            lcd.left_top() + Vec2::new(0.0, lcd.height() * 0.9),
        ],
        Color32::from_white_alpha(14),
    );
    if look == LcdLook::Realistic {
        paint_pixel_grid(painter, lcd, pixels_per_point);
    }
}

/// Thin gaps between LCD pixels, only when each spans ≥3 physical pixels.
fn paint_pixel_grid(painter: &Painter, lcd: Rect, pixels_per_point: f32) {
    let k = lcd.width() / 320.0 * pixels_per_point;
    if k < 3.0 {
        return;
    }
    let width = 1.0 / pixels_per_point;
    let stroke = Stroke::new(
        width,
        Color32::from_black_alpha(if k >= 5.0 { 34 } else { 24 }),
    );
    let step = Vec2::new(lcd.width() / 320.0, lcd.height() / 240.0);
    for i in 1..320 {
        let x = round_to_pixels(
            Pos2::new(lcd.left() + step.x * i as f32, 0.0),
            pixels_per_point,
        )
        .x - width * 0.5;
        painter.line_segment(
            [Pos2::new(x, lcd.top()), Pos2::new(x, lcd.bottom())],
            stroke,
        );
    }
    for j in 1..240 {
        let y = round_to_pixels(
            Pos2::new(0.0, lcd.top() + step.y * j as f32),
            pixels_per_point,
        )
        .y - width * 0.5;
        painter.line_segment(
            [Pos2::new(lcd.left(), y), Pos2::new(lcd.right(), y)],
            stroke,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapping_lands_on_whole_physical_pixels_or_leaves_scale() {
        for ppp in [1.0, 1.25, 1.5, 2.0, 2.5] {
            for scale in [0.31, 0.5, 0.8, 0.95, 1.0, 1.13, 1.37, 1.9, 2.6] {
                let snapped = snap_scale(scale, ppp);
                assert!(snapped <= scale + 1e-6, "{ppp} {scale}");
                if snapped != scale {
                    assert!(is_whole(snapped, ppp), "{ppp} {scale} -> {snapped}");
                    assert!(snapped / scale >= 1.0 - MAX_SNAP_LOSS - 1e-6);
                } else {
                    let k = scale * ppp;
                    assert!(is_whole(scale, ppp) || k < 1.0 || k.floor() / k < 0.9);
                }
            }
        }
        // 2× Retina at a natural scale of 1.0 stays put.
        assert_eq!(snap_scale(1.0, 2.0), 1.0);
        // 1.37 at 2× → 2.74 physical → 2 is a 27% loss: unchanged.
        assert_eq!(snap_scale(1.37, 2.0), 1.37);
        // 1.05 at 2× → 2.1 → 2 is 4.8% smaller: snapped to 1.0.
        assert_eq!(snap_scale(1.05, 2.0), 1.0);
    }

    #[test]
    fn rounding_is_to_physical_pixels() {
        let p = round_to_pixels(Pos2::new(10.3, 7.76), 2.0);
        assert_eq!(p, Pos2::new(10.5, 8.0));
        let p = round_to_pixels(Pos2::new(10.3, 7.76), 1.0);
        assert_eq!(p, Pos2::new(10.0, 8.0));
    }
}
