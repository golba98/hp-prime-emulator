//! Home behaviour measured on the G1 firmware with `ppl parity`. These run
//! everywhere with the bundled font; the pixel-exact comparison needs the
//! firmware and lives in `tests/parity`.
use super::keys::AlphaMode;
use super::*;

fn with_history(entries: usize) -> NativeUiState {
    let mut state = NativeUiState {
        history_font_px: 14.,
        view: NativeView::Home,
        ..NativeUiState::default()
    };
    for n in 1..=entries {
        state.add_history(n.to_string(), n.to_string(), false, None);
    }
    state
}

fn rule_rows(screen: &Grob) -> Vec<i64> {
    // Column 160 lies between an expression and its result.
    (20..202)
        .filter(|&y| screen.get(160, y) == Some(0xe1e1e1))
        .collect()
}

#[test]
fn the_home_menu_offers_save_and_shows_copy_and_show_only_for_a_selection() {
    let mut state = with_history(1);
    assert_eq!(state.home_softkeys(), ["Sto ▸", "", "Save", "", "", ""]);
    state.history_move(-1);
    assert_eq!(state.home_softkeys(), ["Sto ▸", "", "", "", "Copy", "Show"]);
}

#[test]
fn history_rows_are_nineteen_apart_with_a_rule_between_entries() {
    let screen = with_history(3).screen().unwrap();
    assert_eq!(rule_rows(&screen), [165, 184]);
    // One entry has no rule above it.
    assert!(rule_rows(&with_history(1).screen().unwrap()).is_empty());
}

#[test]
fn the_history_stays_in_place_while_the_selection_moves() {
    let mut state = with_history(3);
    let tops = |s: &NativeUiState| s.history_rows().iter().map(|r| r.top).collect::<Vec<_>>();
    let unselected = tops(&state);
    for _ in 0..6 {
        state.history_move(-1);
        assert_eq!(tops(&state), unselected);
    }
    assert_eq!(
        (state.history_position, state.history_result),
        (Some(0), false)
    );
    // The selection is two rows taller than the old one and in the G1's blue.
    let screen = state.screen().unwrap();
    let top = unselected[0];
    assert_eq!(screen.get(0, top + 5), Some(0xadccff));
    assert_eq!(screen.get(0, top + 20), Some(0xadccff));
    assert_ne!(screen.get(0, top + 21), Some(0xadccff));
}

#[test]
fn the_history_scrolls_only_to_reveal_the_selection() {
    let mut state = with_history(30);
    let shown = state.history_rows().len();
    assert!(shown < 30);
    let first_shown = 30 - shown;
    // Moving within the rows shown scrolls nothing.
    for _ in 0..(2 * shown) {
        state.history_move(-1);
    }
    assert_eq!(state.history_position, Some(first_shown));
    assert_eq!(state.history_rows().last().unwrap().index, 29);
    // One entry further up scrolls by that entry.
    state.history_move(-1);
    state.history_move(-1);
    assert_eq!(state.history_position, Some(first_shown - 1));
    assert_eq!(state.history_rows().first().unwrap().index, first_shown - 1);
    assert_eq!(state.history_rows().last().unwrap().index, 28);
}

#[test]
fn an_empty_entry_line_has_no_caret_and_a_typed_one_has_it_before_the_insertion_point() {
    let mut state = with_history(0);
    let column = |s: &NativeUiState, x: i64| {
        let screen = s.screen().unwrap();
        (203..=219)
            .filter(|&y| screen.get(x, y) == Some(0))
            .collect::<Vec<_>>()
    };
    assert!(column(&state, 0).is_empty());
    assert!(column(&state, 1).is_empty());
    state.edit(|e| e.type_text("2"));
    let caret = state.entry_layout(&state.displayed_editor()).cursor(1).0;
    assert_eq!(column(&state, caret), (203..=218).collect::<Vec<_>>());
}

#[test]
fn shift_and_alpha_annunciators_sit_at_the_left_of_the_header() {
    let lit = |shifted, alpha| {
        let mut screen = Grob::screen();
        chrome::header(&mut screen, "Function");
        chrome::annunciators(&mut screen, shifted, alpha);
        let count = |color| {
            (0..320 * 20)
                .filter(|i| screen.get(i % 320, i / 320) == Some(color))
                .count()
        };
        (count(0x00ffff), count(0xffa500))
    };
    assert_eq!(lit(false, AlphaMode::Off), (0, 0));
    assert_eq!(lit(true, AlphaMode::Off), (36, 0));
    assert_eq!(lit(false, AlphaMode::Once { lower: false }), (0, 36));
    assert_eq!(lit(false, AlphaMode::Locked { lower: false }), (0, 54));
    assert_eq!(lit(false, AlphaMode::Locked { lower: true }), (0, 48));
    // Shift then Alpha: Shift stays lit and the one letter is lower case.
    assert_eq!(lit(true, AlphaMode::Once { lower: false }), (36, 30));
    assert_eq!(lit(false, AlphaMode::Once { lower: true }), (0, 30));
}

#[test]
fn shift_then_alpha_keeps_shift_until_the_letter_or_a_second_alpha() {
    let mut alpha = AlphaMode::Off;
    assert!(alpha.press_key(true, false));
    assert_eq!(alpha, AlphaMode::Once { lower: false });
    // The pending Shift turns the letter to lower case.
    let mut typed = alpha;
    assert_eq!(typed.consume(true), Some(true));
    assert_eq!(typed, AlphaMode::Off);
    // A second Alpha locks lower case and uses the Shift up.
    assert!(!alpha.press_key(true, false));
    assert_eq!(alpha, AlphaMode::Locked { lower: true });
    // Without Shift the key is the ordinary Alpha.
    let mut plain = AlphaMode::Off;
    assert!(!plain.press_key(false, false));
    assert_eq!(plain, AlphaMode::Once { lower: false });
}

#[test]
fn the_radian_annunciator_is_green_and_other_angle_modes_draw_nothing_yet() {
    let green = |angle| {
        let mut screen = Grob::screen();
        chrome::set_status("", angle);
        chrome::header(&mut screen, "Function");
        (0..320 * 20)
            .filter(|i| screen.get(i % 320, i / 320) == Some(0x00ff00))
            .count()
    };
    assert_eq!(green(ppl_vm::AngleMode::Radians), 25);
    assert_eq!(green(ppl_vm::AngleMode::Degrees), 0);
}

#[test]
fn the_clock_uses_the_calculator_digits_and_the_battery_stands_beside_it() {
    let mut screen = Grob::screen();
    chrome::set_status("", ppl_vm::AngleMode::Degrees);
    chrome::header(&mut screen, "Function");
    // Only the battery so far; take it away to count the clock alone.
    let mut plain = Grob::screen();
    chrome::header(&mut plain, "Function");
    chrome::clock_and_battery(&mut screen, "18:07");
    let changed = |x0: i64, x1: i64| {
        (0..18)
            .flat_map(|y| (x0..=x1).map(move |x| (x, y)))
            .filter(|&(x, y)| screen.get(x, y) != plain.get(x, y))
            .count()
    };
    // 1, 8, colon, 0, 7 in the calculator's ink; nothing left of the clock.
    assert_eq!(changed(0, 280), 0);
    assert_eq!(changed(281, 285), 10);
    assert_eq!(changed(287, 291), 17);
    assert_eq!(changed(294, 295), 8);
    assert_eq!(changed(299, 303), 19);
    assert_eq!(changed(305, 309), 11);
    assert_eq!(screen.get(283, 1), Some(0xebebeb));
    // The battery: outline, case and green charge.
    assert_eq!(screen.get(315, 1), Some(0));
    assert_eq!(screen.get(315, 5), Some(0x008000));
    assert_eq!(screen.get(313, 3), Some(0xd6dede));
    // Anything that is not HH:MM draws no digits.
    assert_ne!(plain.get(283, 1), Some(0xebebeb));
    // A title bar shows the status that was set for it.
    chrome::set_status("18:07", ppl_vm::AngleMode::Radians);
    let mut titled = Grob::screen();
    chrome::header(&mut titled, "Program Catalog");
    assert_eq!(titled.get(283, 1), Some(0xebebeb));
    assert_eq!(titled.get(304, 11), Some(0x00ff00));
    chrome::set_status("", ppl_vm::AngleMode::Radians);
}

#[test]
fn a_home_error_is_a_message_box_over_home_with_ok_as_the_only_key() {
    assert_eq!(
        chrome::home_error_text("Error: Invalid input (expected an expression, found `;`)"),
        "Error: Syntax Error"
    );
    assert_eq!(
        chrome::home_error_text("Error: Bad argument type\nat line 1"),
        "Error: Bad argument type"
    );
    assert_eq!(
        chrome::home_error_text("Division by zero"),
        "Error: Division by zero"
    );

    let mut state = with_history(1);
    state.edit(|e| e.type_text("2+"));
    let plain = state.screen().unwrap();
    state.message_box = Some("Error: Syntax Error".into());
    let boxed = state.screen().unwrap();
    // A black frame on the firmware's rows, with its shadow below.
    let frame = (0..320)
        .filter(|&x| boxed.get(x, 95) == Some(0))
        .collect::<Vec<_>>();
    assert!(frame.len() > 100, "{}", frame.len());
    let (left, right) = (frame[0], *frame.last().unwrap());
    assert_eq!(boxed.get(left, 141), Some(0));
    assert_eq!(boxed.get(left + 1, 142), Some(0x898989));
    assert_eq!(boxed.get(right + 2, 143), Some(0xe1e1e1));
    assert_eq!(boxed.get(left + 3, 98), Some(0xe8f1f6));
    // The history, the title bar and the typed line stay as they were.
    for (x, y) in [(5, 10), (160, 30), (3, 190)] {
        assert_eq!(boxed.get(x, y), plain.get(x, y), "({x}, {y})");
    }
    // The menu is OK alone: the Sto key has lost its label.
    assert_ne!(
        (0..53).map(|x| boxed.get(x, 230)).collect::<Vec<_>>(),
        (0..53).map(|x| plain.get(x, 230)).collect::<Vec<_>>()
    );
}

#[test]
fn cas_home_keeps_the_application_title_and_adds_the_cas_mark() {
    let mut state = with_history(0);
    state.app_title = "Function".into();
    let plain = state.screen().unwrap();
    state.cas_mode = true;
    let cas = state.screen().unwrap();
    let white = |screen: &Grob| {
        (15..32)
            .flat_map(|x| (10..17).map(move |y| (x, y)))
            .filter(|&(x, y)| screen.get(x, y) == Some(0xffffff))
            .count()
    };
    assert_eq!((white(&plain), white(&cas)), (0, 46));
    // The title itself is unchanged.
    for x in 120..200 {
        assert_eq!(cas.get(x, 8), plain.get(x, 8), "{x}");
    }
}
