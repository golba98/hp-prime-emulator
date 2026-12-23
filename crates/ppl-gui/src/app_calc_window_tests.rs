//! The calculator's own window, driven headlessly through `calculator_window`.
//! No second OS window opens in tests: egui runs viewports embedded here.
use super::*;
use crate::ide::calc_window;

fn window_input(events: Vec<egui::Event>, focused: bool) -> egui::RawInput {
    egui::RawInput {
        focused,
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            calc_window::window_size(1.0),
        )),
        events,
        ..Default::default()
    }
}

fn calculator_app() -> IdeDesktopApp {
    let mut app = IdeDesktopApp::for_window();
    app.presentation = Presentation::Calculator;
    app
}

/// One frame of the calculator window; returns the root viewport commands.
fn frame(
    app: &mut IdeDesktopApp,
    ctx: &egui::Context,
    input: egui::RawInput,
) -> Vec<egui::ViewportCommand> {
    let output = ctx.run(input, |ctx| app.calculator_window(ctx));
    output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|o| o.commands.clone())
        .unwrap_or_default()
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn press_at(pos: egui::Pos2) -> Vec<egui::Event> {
    vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    ]
}

#[test]
fn the_window_focus_is_the_calculator_focus() {
    let ctx = egui::Context::default();
    let mut app = calculator_app();
    frame(&mut app, &ctx, window_input(vec![], true));
    assert!(app.state.calc_input_focus);
    frame(&mut app, &ctx, window_input(vec![], false));
    assert!(!app.state.calc_input_focus);
}

#[test]
fn the_root_window_takes_its_size_and_level_from_the_preferences() {
    let ctx = egui::Context::default();
    let mut app = calculator_app();
    app.state.calc_window.zoom = 1.5;
    app.state.calc_window.on_top = true;
    let commands = frame(&mut app, &ctx, window_input(vec![], true));
    assert!(
        commands.contains(&egui::ViewportCommand::InnerSize(calc_window::window_size(
            1.5
        )))
    );
    assert!(commands.contains(&egui::ViewportCommand::WindowLevel(
        egui::WindowLevel::AlwaysOnTop
    )));
    // Sent once, not every frame.
    let again = frame(&mut app, &ctx, window_input(vec![], true));
    assert!(
        !again
            .iter()
            .any(|c| matches!(c, egui::ViewportCommand::InnerSize(_)))
    );
}

#[test]
fn zoom_shortcuts_step_through_the_presets() {
    let ctx = egui::Context::default();
    let mut app = calculator_app();
    let command = egui::Modifiers::COMMAND;
    frame(
        &mut app,
        &ctx,
        window_input(vec![key(egui::Key::Equals, command)], true),
    );
    assert_eq!(app.state.calc_window.zoom, 1.25);
    frame(
        &mut app,
        &ctx,
        window_input(vec![key(egui::Key::Minus, command)], true),
    );
    frame(
        &mut app,
        &ctx,
        window_input(vec![key(egui::Key::Minus, command)], true),
    );
    assert_eq!(app.state.calc_window.zoom, 0.75);
    frame(
        &mut app,
        &ctx,
        window_input(vec![key(egui::Key::Num0, command)], true),
    );
    assert_eq!(app.state.calc_window.zoom, 1.0);
    // The zoom shortcuts never reach the calculator.
    assert!(app.state.keys_down.is_empty() && app.state.key_events.is_empty());
}

#[test]
fn command_w_quits_the_standalone_calculator() {
    let ctx = egui::Context::default();
    let mut app = calculator_app();
    let commands = frame(
        &mut app,
        &ctx,
        window_input(vec![key(egui::Key::W, egui::Modifiers::COMMAND)], true),
    );
    assert!(commands.contains(&egui::ViewportCommand::Close));
}

#[test]
fn housing_drags_the_window_and_keys_stay_keys() {
    let ctx = egui::Context::default();
    let mut app = calculator_app();
    // `ppl calc` opens on Home, where the digit keys work.
    app.state.native.view = crate::ide::native::NativeView::Home;
    frame(&mut app, &ctx, window_input(vec![], true));
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, calc_window::window_size(1.0));
    let f = calc_window::device_frame(window, ctx.pixels_per_point());

    // Bare bezel beside the branding.
    let commands = frame(
        &mut app,
        &ctx,
        window_input(press_at(f.at(200.0, 20.0)), true),
    );
    assert!(commands.contains(&egui::ViewportCommand::StartDrag));
    let release = egui::Event::PointerButton {
        pos: f.at(200.0, 20.0),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&mut app, &ctx, window_input(vec![release], true));

    // A key: pressed, and the window stays put.
    let seven = crate::ide::keypad::KEYS
        .iter()
        .find(|k| k.code == crate::keymap::KEY_7)
        .unwrap()
        .rect(f.origin, f.scale)
        .center();
    let commands = frame(&mut app, &ctx, window_input(press_at(seven), true));
    assert!(!commands.contains(&egui::ViewportCommand::StartDrag));
    assert!(app.state.keys_down.contains(&crate::keymap::KEY_7));
}

#[test]
fn closing_a_detached_window_docks_the_calculator() {
    let ctx = egui::Context::default();
    let mut app = IdeDesktopApp::for_window();
    app.handle_action(IdeAction::DetachCalculator(true), &ctx);
    assert!(app.state.calc_window.detached && app.calculator_windowed());
    let mut input = window_input(vec![], true);
    input.viewports.insert(
        egui::ViewportId::ROOT,
        egui::ViewportInfo {
            events: vec![egui::ViewportEvent::Close],
            ..Default::default()
        },
    );
    frame(&mut app, &ctx, input);
    assert!(!app.state.calc_window.detached && app.state.show_calculator);
}

#[test]
fn without_second_windows_a_detached_calculator_returns_to_the_dock() {
    // A bare egui context has no viewport integration: viewports embed.
    let ctx = egui::Context::default();
    let mut app = IdeDesktopApp::for_window();
    app.handle_action(IdeAction::DetachCalculator(true), &ctx);
    let _ = ctx.run(window_input(vec![], true), |ctx| {
        app.show_calculator_viewport(ctx)
    });
    assert!(!app.state.calc_window.detached);
}

#[test]
fn standalone_mode_never_detaches_or_docks() {
    let ctx = egui::Context::default();
    let mut app = calculator_app();
    app.handle_action(IdeAction::DetachCalculator(true), &ctx);
    assert!(!app.state.calc_window.detached);
    assert!(app.calculator_windowed());
    app.handle_action(IdeAction::ToggleIdeWindow, &ctx);
    assert!(app.ide_window_open);
    app.handle_action(IdeAction::SetCalculatorZoom(150), &ctx);
    assert_eq!(app.state.calc_window.zoom, 1.5);
}

#[test]
fn window_preferences_persist_and_older_files_still_load() {
    let state = IdeAppState {
        calc_window: calc_window::CalcWindowPrefs {
            zoom: 0.75,
            on_top: true,
            position: Some([120.0, 40.0]),
            detached: true,
        },
        ..Default::default()
    };
    let json = serde_json::to_string(&state.to_persistent()).unwrap();
    let restored: crate::ide::PersistentPanelState = serde_json::from_str(&json).unwrap();
    assert_eq!(restored.calc_window, state.calc_window);
    // A layout file written before the calculator window existed.
    let mut old: serde_json::Value = serde_json::from_str(&json).unwrap();
    old.as_object_mut().unwrap().remove("calc_window");
    let restored: crate::ide::PersistentPanelState = serde_json::from_value(old).unwrap();
    assert_eq!(
        restored.calc_window,
        calc_window::CalcWindowPrefs::default()
    );
}

/// A focused frame with the window's outer position and its monitor known.
fn window_at(position: egui::Pos2, monitor: egui::Vec2) -> egui::RawInput {
    let mut input = window_input(vec![], true);
    let info = input.viewports.entry(egui::ViewportId::ROOT).or_default();
    info.monitor_size = Some(monitor);
    info.outer_rect = Some(egui::Rect::from_min_size(
        position,
        calc_window::window_size(1.0),
    ));
    input
}

#[test]
fn a_root_window_restored_off_every_screen_is_brought_back_once() {
    let monitor = egui::vec2(1440.0, 900.0);
    let moved = |commands: &[egui::ViewportCommand]| {
        commands.iter().find_map(|command| match command {
            egui::ViewportCommand::OuterPosition(position) => Some(*position),
            _ => None,
        })
    };
    let ctx = egui::Context::default();
    let mut app = calculator_app();
    let lost = egui::pos2(9000.0, 50.0);
    let position = moved(&frame(&mut app, &ctx, window_at(lost, monitor)))
        .expect("the window stays off screen");
    assert!((0.0..monitor.x).contains(&position.x) && (0.0..monitor.y).contains(&position.y));
    // Checked once: where the window goes afterwards is the user's choice.
    assert_eq!(
        moved(&frame(&mut app, &ctx, window_at(lost, monitor))),
        None
    );
    // A second display beside this one is plausible and left alone.
    let mut app = calculator_app();
    let beside = egui::pos2(2000.0, 50.0);
    assert_eq!(
        moved(&frame(&mut app, &ctx, window_at(beside, monitor))),
        None
    );
}

/// What a whole application frame asks of the root window's transparency.
fn transparency(app: &mut IdeDesktopApp, ctx: &egui::Context) -> Vec<bool> {
    let output = ctx.run(window_input(vec![], true), |ctx| app.run_frame(ctx));
    output.viewport_output[&egui::ViewportId::ROOT]
        .commands
        .iter()
        .filter_map(|command| match command {
            egui::ViewportCommand::Transparent(transparent) => Some(*transparent),
            _ => None,
        })
        .collect()
}

/// macOS shows the desktop through the title bar of a transparent window.
#[test]
fn only_the_ide_s_own_window_becomes_opaque() {
    let ctx = egui::Context::default();
    let mut ide = IdeDesktopApp::for_window();
    let expected: &[bool] = if cfg!(target_os = "macos") {
        &[false]
    } else {
        &[]
    };
    assert_eq!(transparency(&mut ide, &ctx), expected);
    assert!(transparency(&mut ide, &ctx).is_empty(), "asked once");

    // The calculator's window keeps the transparent corners it opens with.
    let ctx = egui::Context::default();
    let mut calculator = calculator_app();
    assert!(transparency(&mut calculator, &ctx).is_empty());
    assert_eq!(calc_window::builder(false, 1.0).transparent, Some(true));
}
