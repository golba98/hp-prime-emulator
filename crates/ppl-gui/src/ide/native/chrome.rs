//! LCD geometry and colors measured from a legitimate G1 firmware screen.
//! Keep painting and pointer regions in the same 320×240 coordinate system.
use ppl_graphics::{
    Grob,
    text::{draw_text, measure},
};

pub const HEADER_BOTTOM: i64 = 20;
pub const SOFTKEY_TOP: i64 = 220;
const CAPTION_WIDTH: i64 = 314;
const CAPTION_INK: u32 = 0xebebeb;
const HEADER_ROWS: [u32; 18] = [
    0x2562a8, 0x2560a6, 0x265ca3, 0x2658a0, 0x26549e, 0x26519e, 0x26509e, 0x2550a0, 0x2451a3,
    0x2352a7, 0x2254ac, 0x2156b0, 0x2058b5, 0x1f5aba, 0x1e5cbf, 0x1d5ec3, 0x1c5fc6, 0x1b60c9,
];

thread_local! {
    /// The clock text and angle measure every title bar shows.
    static STATUS: std::cell::RefCell<(String, ppl_vm::AngleMode)> =
        const { std::cell::RefCell::new((String::new(), ppl_vm::AngleMode::Radians)) };
}

/// Sets what the title bars show at their right: the clock (`HH:MM`) and
/// the angle measure. The G1 shows them, with the battery, on every screen
/// that has a title bar.
pub fn set_status(clock: &str, angle: ppl_vm::AngleMode) {
    STATUS.with(|status| {
        let mut status = status.borrow_mut();
        if status.0 != clock {
            status.0 = clock.to_owned();
        }
        status.1 = angle;
    });
}

pub fn header(screen: &mut Grob, title: &str) {
    for (row, color) in HEADER_ROWS.into_iter().enumerate() {
        screen.line(0, row as i64, 319, row as i64, color);
    }
    screen.line(0, 18, 319, 18, 0);
    screen.line(0, 19, 319, 19, 0x898989);
    STATUS.with(|status| {
        let status = status.borrow();
        clock_and_battery(screen, &status.0);
        angle_indicator(screen, status.1);
    });
    let width = measure(title, 14.);
    draw_text(
        screen,
        title,
        ((CAPTION_WIDTH - width) / 2).max(2),
        1,
        14.,
        CAPTION_INK,
        Some(316),
        None,
    );
}

pub fn softkeys(screen: &mut Grob, labels: &[&str; 6]) {
    softkeys_with_menus(screen, labels, &[]);
}

pub fn softkeys_with_menus(screen: &mut Grob, labels: &[&str; 6], menus: &[usize]) {
    let background = screen.get(0, 219).unwrap_or(0xffffff);
    let previous_row = (0..320)
        .map(|x| screen.get(x, 219).unwrap_or(background))
        .collect::<Vec<_>>();
    // The calculator's own font resource has the menu arrow as U+25B6; the
    // bundled fallback font has no arrow, so one is drawn for it below.
    let calculator_font = matches!(
        ppl_graphics::text::prime::active_menu_texture(false),
        Some(Ok(_))
    );
    let drawn = ppl_graphics::softkeys::draw(screen, &[]);
    if drawn.is_err() {
        screen.fill_rect(0, SOFTKEY_TOP, 319, 239, 0xffffff);
        draw_text(
            screen,
            "Calculator menu unavailable",
            3,
            222,
            12.,
            0xaa0000,
            Some(314),
            None,
        );
        return;
    }
    for (x, color) in previous_row.into_iter().enumerate() {
        screen.set(x as i64, 219, color);
    }
    for y in 220..240 {
        for x in 0..320 {
            if screen.get(x, y) == Some(0xffffff) {
                screen.set(x, y, background);
            }
        }
    }
    for &index in menus {
        if index < 6 {
            let start = index as i64 * 53;
            let end = if index == 5 { 319 } else { start + 51 };
            screen.line(start, 220, end, 220, 0);
            screen.line(start, 221, end, 221, 0);
            screen.line(start + 1, 221, end - 1, 221, 0x202020);
        }
    }
    for (i, label) in labels.iter().enumerate() {
        let start = i as i64 * 53;
        let end = if i == 5 { 319 } else { start + 51 };
        let with_glyph = label.replace('▸', "▶");
        let arrow = if calculator_font {
            None
        } else {
            label
                .strip_suffix(" ▸")
                .or_else(|| label.strip_suffix(" ▶"))
        };
        let text = arrow.unwrap_or(if calculator_font { &with_glyph } else { label });
        let text_width = measure(text, 14.);
        let width = text_width + if arrow.is_some() { 8 } else { 0 };
        if calculator_font && width > end - start - 1 {
            // Measured on the G1 firmware: a label wider than its key starts
            // four pixels inside it and its ink is cut at the key's edge,
            // through a glyph if need be.
            let (inner_left, inner_right) = (start + 1, end - 1);
            let mut area = screen.sub(inner_left, 221, inner_right + 1, 239);
            draw_text(&mut area, text, 4, 1, 14., 0xefefef, None, None);
            for y in 0..18 {
                for x in 0..=(inner_right - inner_left) {
                    if let Some(color) = area.get(x, y) {
                        screen.set(inner_left + x, 221 + y, color);
                    }
                }
            }
            continue;
        }
        let x = start + ((end - start + 1 - width) / 2).max(2);
        draw_text(
            screen,
            text,
            x,
            222,
            14.,
            0xefefef,
            Some(end - start - 3),
            None,
        );
        if arrow.is_some() {
            for row in 0..7i64 {
                screen.line(
                    x + text_width + 4,
                    226 + row,
                    x + text_width + 4 + 3 - (row - 3).abs(),
                    226 + row,
                    0xefefef,
                );
            }
        }
    }
}

fn stamp(screen: &mut Grob, x: i64, y: i64, color: u32, rows: &[&str]) {
    for (row, line) in rows.iter().enumerate() {
        for (column, mark) in line.bytes().enumerate() {
            if mark == b'#' {
                screen.set(x + column as i64, y + row as i64, color);
            }
        }
    }
}

/// The message a G1 shows for a Home error: unparsable input is a syntax
/// error; anything else keeps its own first line.
pub fn home_error_text(error: &str) -> String {
    let line = error.lines().next().unwrap_or_default().trim();
    if line.contains("Invalid input (expected") || line.contains("Syntax Error") {
        return "Error: Syntax Error".into();
    }
    if line.starts_with("Error:") {
        line.to_owned()
    } else {
        format!("Error: {line}")
    }
}

/// The G1's error message box, centred over the screen, with OK as the only
/// menu key. Frame, shadow, colours and text position were measured on the
/// firmware. The round error sign is drawn here and is not HP's artwork, so
/// its pixels differ from the calculator's.
pub fn message_box(screen: &mut Grob, text: &str) {
    const SIGN: i64 = 34;
    let text_width = measure(text, 14.).min(250);
    let width = 1 + 6 + SIGN + 5 + text_width + 7 + 1;
    // Centred with its two-pixel shadow.
    let (left, top) = ((320 - width - 2) / 2, 95);
    let (right, bottom) = (left + width - 1, top + 46);
    screen.fill_rect(left, top, right, bottom, 0);
    screen.fill_rect(left + 1, top + 1, right - 1, bottom - 1, 0xe8f1f6);
    // The shadow at the right and below.
    screen.line(right + 1, top + 1, right + 1, bottom + 1, 0x898989);
    screen.line(left + 1, bottom + 1, right + 1, bottom + 1, 0x898989);
    screen.line(right + 2, top + 2, right + 2, bottom + 2, 0xe1e1e1);
    screen.line(left + 2, bottom + 2, right + 2, bottom + 2, 0xe1e1e1);
    // A dark red disc with a white cross.
    let (cx, cy, radius) = (left + 7 + SIGN / 2, top + 7 + SIGN / 2, SIGN / 2);
    for y in -radius..radius {
        for x in -radius..radius {
            let distance = (2 * x + 1) * (2 * x + 1) + (2 * y + 1) * (2 * y + 1);
            if distance <= 4 * radius * radius {
                let cross = (x - y).abs() <= 2 || (x + y + 1).abs() <= 2;
                let arm = x.abs().max(y.abs()) <= 9;
                let color = if cross && arm { 0xffffff } else { 0x9c0000 };
                screen.set(cx + x, cy + y, color);
            }
        }
    }
    draw_text(
        screen,
        text,
        left + 7 + SIGN + 5,
        top + 16,
        14.,
        0,
        Some(text_width),
        None,
    );
    softkeys(screen, &["", "", "", "", "", "OK"]);
}

/// The header clock (`HH:MM`) in the G1 firmware's own 5x7 digits, and the
/// battery sign beside it as the firmware engine shows it: full. Both lie in
/// the region `ppl parity` masks, because they follow the host's time and
/// power; the shapes were read from firmware frames.
pub fn clock_and_battery(screen: &mut Grob, clock: &str) {
    const DIGITS: [[&str; 7]; 10] = [
        [
            ".###.", "#...#", "#..##", "#.#.#", "##..#", "#...#", ".###.",
        ],
        [
            "..#..", ".##..", "..#..", "..#..", "..#..", "..#..", ".###.",
        ],
        [
            ".###.", "#...#", "....#", "..##.", ".#...", "#....", "#####",
        ],
        [
            ".###.", "#...#", "....#", ".###.", "....#", "#...#", ".###.",
        ],
        [
            "...#.", "..##.", ".#.#.", "#..#.", "#####", "...#.", "...#.",
        ],
        [
            "#####", "#....", "####.", "....#", "....#", "#...#", ".###.",
        ],
        [
            "..##.", ".#...", "#....", "####.", "#...#", "#...#", ".###.",
        ],
        [
            "#####", "....#", "...#.", "..#..", ".#...", ".#...", ".#...",
        ],
        [
            ".###.", "#...#", "#...#", ".###.", "#...#", "#...#", ".###.",
        ],
        [
            ".###.", "#...#", "#...#", ".####", "....#", "...#.", ".##..",
        ],
    ];
    const COLON: [&str; 6] = ["", "##", "##", "", "##", "##"];
    const INK: u32 = 0xebebeb;
    let digits = clock
        .bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| usize::from(b - b'0'))
        .collect::<Vec<_>>();
    if digits.len() == 4 {
        for (digit, x) in digits.into_iter().zip([281, 287, 299, 305]) {
            stamp(screen, x, 1, INK, &DIGITS[digit]);
        }
        stamp(screen, 294, 1, INK, &COLON);
    }
    // The battery: a black outline, a light case and a green charge.
    const BATTERY: [&str; 16] = [
        "..kkk..", ".kkkkk.", "kcccccK", "kcgggcK", "kcgggcK", "kcgggcK", "kcgggcK", "kcgggcK",
        "kcgggcK", "kdgggdK", "kdgggdK", "kdgggdK", "kdgggdK", "kdgggdK", "kdddddK", ".kkkkk.",
    ];
    for (row, line) in BATTERY.iter().enumerate() {
        for (column, mark) in line.bytes().enumerate() {
            let color = match mark {
                b'k' | b'K' => 0x000000,
                b'c' => 0xd6dede,
                b'd' => 0xd6e7e7,
                b'g' => 0x008000,
                _ => continue,
            };
            screen.set(312 + column as i64, 1 + row as i64, color);
        }
    }
}

/// The small `CAS` mark the G1 shows at the left of the title bar while
/// Home is in CAS mode; the title stays the application's name.
pub fn cas_mark(screen: &mut Grob) {
    const CAS: [&str; 7] = [
        ".###...###...###.",
        "#...#.#...#.#...#",
        "#.....#...#.#....",
        "#.....#####..###.",
        "#.....#...#.....#",
        "#...#.#...#.#...#",
        ".###..#...#..###.",
    ];
    stamp(screen, 15, 10, 0xffffff, &CAS);
}

/// The Shift and Alpha annunciators at the left of the header, pixel for
/// pixel as the G1 firmware draws them: Shift in cyan, Alpha in orange,
/// `A..Z` or `a..z` for one character and an arrow with `AZ` or `az` for
/// the lock.
pub fn annunciators(screen: &mut Grob, shifted: bool, alpha: super::keys::AlphaMode) {
    use super::keys::AlphaMode;
    const SHIFT: [&str; 7] = [
        "..#....###.",
        ".###..#...#",
        "#####.#....",
        ".###...###.",
        ".###......#",
        ".###..#...#",
        ".###...###.",
    ];
    const UPPER_ONCE: [&str; 7] = [
        ".###........#####",
        "#...#...........#",
        "#...#..........#.",
        "#####.........#..",
        "#...#........#...",
        "#...#.......#....",
        "#...#.#.#.#.#####",
    ];
    const UPPER_LOCK: [&str; 7] = [
        "..#....###..#####",
        ".###..#...#.....#",
        "#####.#...#....#.",
        ".###..#####...#..",
        ".###..#...#..#...",
        ".###..#...#.#....",
        ".###..#...#.#####",
    ];
    const LOWER_ONCE: [&str; 7] = [
        ".................",
        ".................",
        ".###........#####",
        "....#..........#.",
        ".####.........#..",
        "#...#........#...",
        ".####.#.#.#.#####",
    ];
    const LOWER_LOCK: [&str; 7] = [
        "..#..............",
        ".###.............",
        "#####..###..#####",
        ".###......#....#.",
        ".###...####...#..",
        ".###..#...#..#...",
        ".###...####.#####",
    ];
    if shifted {
        stamp(screen, 1, 1, 0x00ffff, &SHIFT);
    }
    let alpha = match alpha {
        AlphaMode::Off => return,
        // A pending Shift turns the one character to the other case.
        AlphaMode::Once { lower } if lower == shifted => &UPPER_ONCE,
        AlphaMode::Once { .. } => &LOWER_ONCE,
        AlphaMode::Locked { lower: false } => &UPPER_LOCK,
        AlphaMode::Locked { lower: true } => &LOWER_LOCK,
    };
    stamp(screen, 15, 1, 0xffa500, alpha);
}

/// The angle annunciator of the header, as the G1 firmware draws it in
/// radian mode: the angle sign and a pi, in green, left of the battery.
/// The degree and gradian signs have not been captured from the firmware
/// yet, so nothing is drawn for them.
pub fn angle_indicator(screen: &mut Grob, angle: ppl_vm::AngleMode) {
    const RADIANS: [&str; 6] = [
        "....#......",
        "...#..#####",
        "..#....#.#.",
        ".##....#.#.",
        "#..#...#.#.",
        "#####..#.#.",
    ];
    if angle == ppl_vm::AngleMode::Radians {
        stamp(screen, 300, 11, 0x00ff00, &RADIANS);
    }
}

/// The last G1 button is two pixels wider than the other five.
pub fn softkey_index(x: i64) -> usize {
    (x.clamp(0, 319) / 53).min(5) as usize
}
