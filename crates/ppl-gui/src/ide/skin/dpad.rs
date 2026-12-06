//! The four-way navigation rocker: a disc that tilts towards the pressed
//! direction, printed arrows, and an inert pivot in the centre.
use super::{Frame, material, palette};
use egui::{Color32, Painter, Pos2, Stroke, Vec2};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};

/// Navigation pad centre and radii in reference units.
pub const CENTER: (f32, f32) = (187.0, 367.0);
pub const RIM_RADIUS: f32 = 42.0;
pub const DISC_RADIUS: f32 = 38.5;
pub const PIVOT_RADIUS: f32 = 9.5;
/// Distance of each printed arrow from the centre.
pub const ARROW_DISTANCE: f32 = 27.0;

/// (keycode, direction angle with y down).
pub const DIRECTIONS: [(i64, f32); 4] = [(2, -FRAC_PI_2), (7, PI), (8, 0.0), (12, FRAC_PI_2)];

/// Travel per direction, in [`DIRECTIONS`] order, and the hovered direction.
#[derive(Debug, Clone, Copy, Default)]
pub struct PadLook {
    pub press: [f32; 4],
    pub hover: Option<i64>,
    pub enabled: bool,
}

pub fn center(f: Frame) -> Pos2 {
    f.at(CENTER.0, CENTER.1)
}

/// Where the arrow for `code` is printed.
pub fn arrow_position(f: Frame, code: i64) -> Option<Pos2> {
    DIRECTIONS
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, a)| center(f) + Vec2::angled(*a) * f.s(ARROW_DISTANCE))
}

pub fn paint(painter: &Painter, f: Frame, look: PadLook) {
    let c = center(f);
    material::shadow(
        painter,
        egui::Rect::from_center_size(c, Vec2::splat(f.s(RIM_RADIUS * 2.0))),
        f.s(RIM_RADIUS),
        Vec2::new(0.0, f.s(1.5)),
        f.s(3.0),
        Color32::from_black_alpha(180),
    );
    painter.circle_filled(c, f.s(RIM_RADIUS), palette::DPAD_RIM);
    // The tilt moves the whole disc slightly towards the pressed side.
    let mut shift = Vec2::ZERO;
    for ((_, angle), press) in DIRECTIONS.iter().zip(look.press) {
        shift += Vec2::angled(*angle) * press.clamp(0.0, 1.0) * f.s(0.9);
    }
    let disc = c + shift;
    material::circle_gradient(
        painter,
        disc,
        f.s(DISC_RADIUS),
        Vec2::new(0.0, 1.0),
        &[(0.0, palette::DPAD_TOP), (1.0, palette::DPAD_BOTTOM)],
    );
    painter.circle_stroke(
        disc,
        f.s(DISC_RADIUS - 0.6),
        Stroke::new(f.s(0.9), Color32::from_white_alpha(30)),
    );
    for ((code, angle), press) in DIRECTIONS.iter().zip(look.press) {
        let (start, end) = (angle - FRAC_PI_4, angle + FRAC_PI_4);
        let radius = f.s(DISC_RADIUS - 1.0);
        if press > 0.0 {
            // Pressed side goes into shadow, the opposite side catches light.
            material::sector(
                painter,
                disc,
                radius,
                start,
                end,
                Color32::from_black_alpha((90.0 * press) as u8),
            );
            material::sector(
                painter,
                disc,
                radius,
                start + PI,
                end + PI,
                Color32::from_white_alpha((14.0 * press) as u8),
            );
        } else if look.enabled && look.hover == Some(*code) {
            material::sector(
                painter,
                disc,
                radius,
                start,
                end,
                Color32::from_white_alpha(10),
            );
        }
    }
    for ((code, angle), press) in DIRECTIONS.iter().zip(look.press) {
        let tip_dir = Vec2::angled(*angle);
        let at = disc + tip_dir * f.s(ARROW_DISTANCE);
        let side = tip_dir.rot90();
        let (len, half) = (f.s(5.5), f.s(5.0));
        let colour = if press > 0.0 {
            palette::ARROW_ACTIVE
        } else if look.enabled && look.hover == Some(*code) {
            material::lerp(palette::ARROW, palette::ARROW_ACTIVE, 0.6)
        } else {
            palette::ARROW
        };
        material::polygon(
            painter,
            vec![
                at + tip_dir * len * 0.5,
                at - tip_dir * len * 0.5 + side * half,
                at - tip_dir * len * 0.5 - side * half,
            ],
            colour,
        );
    }
    // Inert pivot cap.
    material::circle_gradient(
        painter,
        disc,
        f.s(PIVOT_RADIUS),
        Vec2::new(0.0, 1.0),
        &[(0.0, palette::DPAD_BOTTOM), (1.0, palette::DPAD_TOP)],
    );
    painter.circle_stroke(
        disc,
        f.s(PIVOT_RADIUS),
        Stroke::new(f.s(0.8), Color32::from_black_alpha(160)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ide::keypad::navigation_at;

    #[test]
    fn every_printed_arrow_hits_its_own_direction() {
        for scale in [0.6, 1.0, 2.25] {
            let f = Frame {
                origin: Pos2::new(13.0, 7.0),
                scale,
            };
            for (code, _) in DIRECTIONS {
                let at = arrow_position(f, code).unwrap();
                assert_eq!(navigation_at(at, center(f), scale), Some(code));
            }
            assert_eq!(navigation_at(center(f), center(f), scale), None);
        }
    }
}
