//! A single keycap: shadow, skirt, travelling face, legends and icons.
use super::{Frame, LegendFonts, faded, material, palette};
use crate::ide::keypad::KeyDef;
use egui::{Align2, Color32, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

/// Dynamic state of one key for painting.
#[derive(Debug, Clone, Copy, Default)]
pub struct KeyLook {
    /// Travel, 0 (up) to 1 (fully pressed); animated by the caller.
    pub press: f32,
    pub hover: bool,
    pub enabled: bool,
    /// A modifier key whose mode is currently active.
    pub latched: bool,
}

/// Maximum face travel in reference units.
pub const TRAVEL: f32 = 1.6;

pub const SHIFT_CODE: i64 = 41;
pub const ALPHA_CODE: i64 = 36;

/// Whether a key belongs to the charcoal upper face.
pub fn is_dark(key: &KeyDef) -> bool {
    key.code < 14
}

/// The face rectangle for a given travel (reference units scaled by `f`).
pub fn face_rect(f: Frame, key: &KeyDef, press: f32) -> Rect {
    let [x0, y0, x1, y1] = key.bounds;
    let travel = TRAVEL * press.clamp(0.0, 1.0);
    f.rect(
        x0 + 1.3,
        y0 + 0.8 + travel,
        x1 - 1.3,
        y1 - 2.6 + travel * 0.6,
    )
}

pub fn paint(painter: &Painter, f: Frame, fonts: &LegendFonts, key: &KeyDef, look: KeyLook) {
    let dark = is_dark(key);
    let [x0, y0, x1, y1] = key.bounds;
    let bounds = f.rect(x0, y0, x1, y1);
    let radius = f.s(if dark { 6.0 } else { 5.0 });
    let press = look.press.clamp(0.0, 1.0);
    // Drop shadow shrinks as the key goes down.
    material::shadow(
        painter,
        bounds.shrink(f.s(0.5)),
        radius,
        Vec2::new(0.0, f.s(1.8 * (1.0 - press) + 0.3)),
        f.s(2.6 - press),
        Color32::from_black_alpha(if dark { 190 } else { 120 }),
    );
    // Skirt: the key's side wall, visible below the face.
    painter.rect_filled(
        bounds,
        radius,
        if dark {
            palette::DARK_KEY_SKIRT
        } else {
            palette::LIGHT_KEY_SKIRT
        },
    );
    let face = face_rect(f, key, press);
    let (mut top, mut bottom) = if dark {
        (palette::DARK_KEY_TOP, palette::DARK_KEY_BOTTOM)
    } else {
        (palette::LIGHT_KEY_TOP, palette::LIGHT_KEY_BOTTOM)
    };
    let light = if look.hover && look.enabled {
        1.06
    } else {
        1.0
    } * (1.0 - 0.10 * press);
    top = material::shade(top, light);
    bottom = material::shade(bottom, light);
    material::vertical_gradient(painter, face, radius * 0.85, &[(0.0, top), (1.0, bottom)]);
    // Specular top edge.
    material::bevel(
        painter,
        face,
        radius * 0.85,
        f.s(0.9),
        Color32::from_white_alpha(if dark { 52 } else { 200 }),
        Color32::TRANSPARENT,
    );
    paint_legends(painter, f, fonts, key, face, dark);
    if look.latched {
        let colour = if key.code == ALPHA_CODE {
            palette::ALPHA_KEY
        } else {
            palette::SHIFT_KEY
        };
        painter.rect_stroke(
            bounds.expand(f.s(1.2)),
            radius + f.s(1.2),
            Stroke::new(f.s(1.6), faded(colour, 0.9)),
            StrokeKind::Outside,
        );
    }
    if !look.enabled {
        painter.rect_filled(
            bounds,
            radius,
            Color32::from_black_alpha(if dark { 90 } else { 70 }),
        );
    }
}

fn paint_legends(
    painter: &Painter,
    f: Frame,
    fonts: &LegendFonts,
    key: &KeyDef,
    face: Rect,
    dark: bool,
) {
    let primary = if dark {
        palette::DARK_KEY_TEXT
    } else {
        palette::LIGHT_KEY_TEXT
    };
    let shifted = if dark {
        palette::SHIFT_ON_DARK
    } else {
        palette::SHIFT_ON_LIGHT
    };
    let has_lower = !key.secondary.is_empty() || !key.alpha.is_empty();
    // Face height in reference units: the short upper keys need tighter type.
    let face_h = face.height() / f.scale;
    let label_y = if has_lower {
        face.top() + face.height() * if face_h < 30.0 { 0.33 } else { 0.36 }
    } else {
        face.center().y
    };
    let label_at = Pos2::new(face.center().x, label_y);
    match key.code {
        SHIFT_CODE | ALPHA_CODE => {
            let band = Rect::from_min_max(
                face.min + Vec2::splat(f.s(2.2)),
                Pos2::new(face.right() - f.s(2.2), face.top() + face.height() * 0.52),
            );
            let colour = if key.code == ALPHA_CODE {
                palette::ALPHA_KEY
            } else {
                palette::SHIFT_KEY
            };
            material::vertical_gradient(
                painter,
                band,
                f.s(2.5),
                &[
                    (0.0, material::shade(colour, 1.15)),
                    (1.0, material::shade(colour, 0.88)),
                ],
            );
            painter.text(
                band.center(),
                Align2::CENTER_CENTER,
                key.label,
                fonts.bold(f.s(12.5)),
                Color32::WHITE,
            );
        }
        5 => home_icon(painter, f, label_at, primary),
        15 => toolbox_icon(painter, f, label_at, primary),
        16 => template_icon(painter, f, label_at, primary),
        19 => backspace_icon(painter, f, label_at, primary),
        48 => {
            painter.circle_filled(label_at, f.s(2.6), primary);
        }
        _ => {
            let size = if dark {
                (face_h * if has_lower { 0.47 } else { 0.40 }).min(12.5)
            } else if key.label.chars().all(|c| c.is_ascii_digit()) {
                21.0
            } else if matches!(key.label, "÷" | "×" | "−" | "+") {
                19.0
            } else if key.label.chars().count() > 4 {
                11.5
            } else {
                13.5
            };
            painter.text(
                label_at,
                Align2::CENTER_CENTER,
                key.label,
                fonts.bold(f.s(size)),
                primary,
            );
        }
    }
    let small = fonts.regular(f.s((face_h * 0.30).clamp(7.5, 9.5)));
    let baseline = face.bottom() - f.s((face_h * 0.16).clamp(3.8, 6.0));
    if !key.secondary.is_empty() {
        let (pos, align) = if key.alpha.is_empty() {
            (Pos2::new(face.center().x, baseline), Align2::CENTER_CENTER)
        } else {
            (
                Pos2::new(face.left() + f.s(3.5), baseline),
                Align2::LEFT_CENTER,
            )
        };
        painter.text(pos, align, key.secondary, small.clone(), shifted);
    }
    if !key.alpha.is_empty() {
        painter.text(
            Pos2::new(face.right() - f.s(3.5), baseline),
            Align2::RIGHT_CENTER,
            key.alpha,
            small,
            palette::ALPHA_LEGEND,
        );
    }
}

/// The PC key for `key`, on a tag at its upper-right corner. Painted after
/// every keycap so no neighbour covers it.
pub fn paint_pc_label(
    painter: &Painter,
    f: Frame,
    fonts: &LegendFonts,
    key: &KeyDef,
    label: &str,
    opacity: f32,
) {
    if opacity <= 0.0 {
        return;
    }
    let [x0, y0, x1, y1] = key.bounds;
    let bounds = f.rect(x0, y0, x1, y1);
    let font = fonts.bold(f.s(8.5));
    let galley = painter.layout_no_wrap(label.to_owned(), font, Color32::from_rgb(20, 20, 20));
    let pad = Vec2::new(f.s(2.5), f.s(1.0));
    let size = galley.size() + pad * 2.0;
    let pill = Rect::from_min_size(
        Pos2::new(bounds.right() - size.x + f.s(3.0), bounds.top() - f.s(4.0)),
        size,
    );
    painter.rect_filled(
        pill,
        f.s(3.0),
        faded(Color32::from_rgb(255, 214, 92), opacity),
    );
    painter.rect_stroke(
        pill,
        f.s(3.0),
        Stroke::new(f.s(0.6), Color32::from_black_alpha((140.0 * opacity) as u8)),
        StrokeKind::Inside,
    );
    painter.galley(pill.min + pad, galley, faded(Color32::BLACK, opacity));
}

fn home_icon(painter: &Painter, f: Frame, c: Pos2, colour: Color32) {
    let s = Stroke::new(f.s(1.5), colour);
    let p = |x: f32, y: f32| c + Vec2::new(x, y) * f.scale;
    painter.line_segment([p(-9.0, 0.5), p(0.0, -7.5)], s);
    painter.line_segment([p(0.0, -7.5), p(9.0, 0.5)], s);
    painter.rect_stroke(
        Rect::from_min_max(p(-6.0, -1.5), p(6.0, 7.0)),
        0.0,
        s,
        StrokeKind::Middle,
    );
    painter.rect_filled(Rect::from_min_max(p(-1.6, 2.5), p(1.6, 7.0)), 0.0, colour);
}

fn toolbox_icon(painter: &Painter, f: Frame, c: Pos2, colour: Color32) {
    let p = |x: f32, y: f32| c + Vec2::new(x, y) * f.scale;
    let body = Rect::from_min_max(p(-12.0, -4.0), p(12.0, 7.0));
    painter.rect_filled(body, f.s(1.2), colour);
    painter.rect_stroke(
        Rect::from_min_max(p(-4.5, -7.5), p(4.5, -4.0)),
        f.s(1.0),
        Stroke::new(f.s(1.4), colour),
        StrokeKind::Middle,
    );
    painter.line_segment(
        [p(-12.0, 1.0), p(12.0, 1.0)],
        Stroke::new(f.s(0.9), palette::LIGHT_KEY_BOTTOM),
    );
    painter.rect_filled(
        Rect::from_center_size(p(0.0, 1.0), Vec2::new(4.0, 3.0) * f.scale),
        0.0,
        palette::LIGHT_KEY_TOP,
    );
}

fn template_icon(painter: &Painter, f: Frame, c: Pos2, colour: Color32) {
    let p = |x: f32, y: f32| c + Vec2::new(x, y) * f.scale;
    let s = Stroke::new(f.s(1.2), colour);
    // A base box with superscript and subscript slots.
    painter.rect_stroke(
        Rect::from_min_max(p(-10.0, -5.0), p(0.0, 5.0)),
        0.0,
        s,
        StrokeKind::Middle,
    );
    painter.rect_stroke(
        Rect::from_min_max(p(2.5, -8.0), p(8.5, -2.0)),
        0.0,
        s,
        StrokeKind::Middle,
    );
    painter.rect_stroke(
        Rect::from_min_max(p(2.5, 2.0), p(8.5, 8.0)),
        0.0,
        s,
        StrokeKind::Middle,
    );
}

fn backspace_icon(painter: &Painter, f: Frame, c: Pos2, colour: Color32) {
    let p = |x: f32, y: f32| c + Vec2::new(x, y) * f.scale;
    let outline = vec![
        p(-11.0, 0.0),
        p(-5.0, -6.5),
        p(10.0, -6.5),
        p(10.0, 6.5),
        p(-5.0, 6.5),
    ];
    painter.add(egui::Shape::closed_line(
        outline,
        Stroke::new(f.s(1.4), colour),
    ));
    let s = Stroke::new(f.s(1.4), colour);
    painter.line_segment([p(-1.0, -3.0), p(5.0, 3.0)], s);
    painter.line_segment([p(5.0, -3.0), p(-1.0, 3.0)], s);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ide::keypad::KEYS;

    #[test]
    fn face_travels_down_and_stays_inside_the_key() {
        let f = Frame {
            origin: Pos2::ZERO,
            scale: 2.0,
        };
        for key in KEYS.iter().filter(|k| !k.directional()) {
            let up = face_rect(f, key, 0.0);
            let down = face_rect(f, key, 1.0);
            let [x0, y0, x1, y1] = key.bounds;
            let bounds = f.rect(x0, y0, x1, y1);
            assert!(down.top() > up.top(), "{}", key.label);
            assert!(
                bounds.contains_rect(up) && bounds.contains_rect(down),
                "{}",
                key.label
            );
            assert!((down.top() - up.top() - TRAVEL * f.scale).abs() < 1e-3);
        }
    }
}
