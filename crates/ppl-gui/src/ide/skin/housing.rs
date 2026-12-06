//! Shell, metal trim, glossy upper face, brushed key bank and LCD glass.
use super::{Frame, LegendFonts, SkinPrefs, faded, material, palette};
use egui::{Align2, Color32, Painter, Pos2, Stroke, StrokeKind, Vec2};

/// Reference-space extent of the brushed lower key bank.
pub const BANK: [f32; 4] = [15.0, 417.0, 366.0, 776.0];
/// Reference-space extent of the black glass around the LCD.
pub const GLASS: [f32; 4] = [18.0, 44.0, 363.0, 311.0];

/// Paints everything behind the LCD and keys. `drop_shadow` adds a soft
/// shadow around the body (for a transparent standalone window).
pub fn paint(
    painter: &Painter,
    f: Frame,
    prefs: &SkinPrefs,
    fonts: &LegendFonts,
    drop_shadow: bool,
) {
    let body = f.rect(0.0, 0.0, 381.0, 797.0);
    if drop_shadow {
        material::shadow(
            painter,
            body.shrink(f.s(4.0)),
            f.s(26.0),
            Vec2::new(0.0, f.s(6.0)),
            f.s(14.0),
            Color32::from_black_alpha(120),
        );
    }
    // Graphite shell with a lit upper edge.
    material::vertical_gradient(
        painter,
        body,
        f.s(22.0),
        &[(0.0, palette::SHELL_TOP), (1.0, palette::SHELL_BOTTOM)],
    );
    painter.rect_stroke(
        body.shrink(f.s(0.5)),
        f.s(22.0),
        Stroke::new(f.s(1.0), Color32::from_white_alpha(38)),
        StrokeKind::Inside,
    );
    // Satin metal trim ring around the face.
    material::vertical_gradient(
        painter,
        f.rect(4.0, 4.0, 377.0, 793.0),
        f.s(19.0),
        &[
            (0.0, palette::TRIM_LIGHT),
            (0.08, palette::TRIM_MID),
            (0.55, palette::TRIM_DARK),
            (1.0, palette::TRIM_MID),
        ],
    );
    // The black face carries the LCD and the function keys.
    material::vertical_gradient(
        painter,
        f.rect(7.0, 7.0, 374.0, 790.0),
        f.s(16.0),
        &[(0.0, palette::FACE_TOP), (1.0, palette::FACE_BOTTOM)],
    );
    // A faint gloss across the top of the face.
    material::vertical_gradient(
        painter,
        f.rect(9.0, 9.0, 372.0, 120.0),
        f.s(14.0),
        &[
            (0.0, Color32::from_white_alpha(18)),
            (1.0, Color32::TRANSPARENT),
        ],
    );
    paint_bank(painter, f);
    paint_glass(painter, f);
    if prefs.branding {
        paint_branding(painter, f, fonts);
    }
}

fn paint_bank(painter: &Painter, f: Frame) {
    let [x0, y0, x1, y1] = BANK;
    let bank = f.rect(x0, y0, x1, y1);
    // The bank sits slightly proud of the face: shadow above, light edge.
    material::shadow(
        painter,
        bank,
        f.s(9.0),
        Vec2::new(0.0, -f.s(1.0)),
        f.s(3.0),
        Color32::from_black_alpha(140),
    );
    material::vertical_gradient(
        painter,
        bank,
        f.s(9.0),
        &[
            (0.0, palette::BANK_TOP),
            (
                0.5,
                material::lerp(palette::BANK_TOP, palette::BANK_BOTTOM, 0.45),
            ),
            (1.0, palette::BANK_BOTTOM),
        ],
    );
    // Brushed finish: faint horizontal grain, deterministic.
    let lines = (bank.height() / 1.6).clamp(0.0, 400.0) as usize;
    let mut seed: u32 = 0x9E37_79B9;
    for i in 0..lines {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let y = bank.top() + (i as f32 + 0.5) * bank.height() / lines.max(1) as f32;
        let alpha = (seed % 9) as u8 + 3;
        let colour = if seed & 0x100 == 0 {
            Color32::from_white_alpha(alpha * 2)
        } else {
            Color32::from_black_alpha(alpha)
        };
        let inset = f.s(9.0);
        painter.line_segment(
            [
                Pos2::new(bank.left() + inset, y),
                Pos2::new(bank.right() - inset, y),
            ],
            Stroke::new(f.s(0.5).max(0.35), colour),
        );
    }
    material::bevel(
        painter,
        bank,
        f.s(9.0),
        f.s(1.0),
        Color32::from_white_alpha(170),
        Color32::from_black_alpha(60),
    );
}

fn paint_glass(painter: &Painter, f: Frame) {
    let [x0, y0, x1, y1] = GLASS;
    let glass = f.rect(x0, y0, x1, y1);
    material::vertical_gradient(
        painter,
        glass,
        f.s(7.0),
        &[
            (0.0, material::shade(palette::GLASS, 1.6)),
            (0.12, palette::GLASS),
            (1.0, palette::GLASS),
        ],
    );
    painter.rect_stroke(
        glass,
        f.s(7.0),
        Stroke::new(f.s(0.8), Color32::from_white_alpha(22)),
        StrokeKind::Inside,
    );
    // The LCD's recess: a dark well just larger than the panel.
    let well = f.rect(
        super::LCD_ORIGIN.x - 3.0,
        super::LCD_ORIGIN.y - 3.0,
        super::LCD_ORIGIN.x + super::LCD_SIZE.x + 3.0,
        super::LCD_ORIGIN.y + super::LCD_SIZE.y + 3.0,
    );
    painter.rect_filled(well, f.s(2.0), Color32::from_rgb(3, 3, 4));
}

fn paint_branding(painter: &Painter, f: Frame, fonts: &LegendFonts) {
    let title = painter.text(
        f.at(22.0, 27.0),
        Align2::LEFT_CENTER,
        "HP Prime",
        fonts.bold(f.s(15.0)),
        Color32::from_gray(236),
    );
    painter.text(
        Pos2::new(title.right() + f.s(6.0), f.at(0.0, 27.5).y),
        Align2::LEFT_CENTER,
        "Graphing Calculator",
        fonts.regular(f.s(11.5)),
        Color32::from_gray(176),
    );
    // Round metal badge.
    let c = f.at(342.0, 27.0);
    material::circle_gradient(
        painter,
        c,
        f.s(12.5),
        Vec2::new(0.0, 1.0),
        &[
            (0.0, Color32::from_gray(250)),
            (1.0, Color32::from_gray(178)),
        ],
    );
    painter.circle_stroke(
        c,
        f.s(12.5),
        Stroke::new(f.s(0.8), faded(Color32::BLACK, 0.6)),
    );
    painter.text(
        c + Vec2::new(0.0, -f.s(0.5)),
        Align2::CENTER_CENTER,
        "hp",
        fonts.bold(f.s(15.0)),
        Color32::from_gray(16),
    );
}
