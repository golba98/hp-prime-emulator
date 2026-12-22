//! The Native calculator's clock shows the computer's local time, the same
//! one in the status bar and in programs (`DATE`, `TIME`).
use super::*;
use ppl_vm::Host;
use std::sync::Arc;

#[cfg(unix)]
const CHILD: &str = "PPL_TEST_CLOCK_CHILD";

/// What a program and the status bar read. Taken twice around the frame, so
/// a minute that ends in between is not a difference.
fn clocks() -> ([crate::local_clock::CivilTime; 2], String) {
    let mut host = crate::host::GuiHost::new(Arc::new(crate::host::GuiSharedState::new()));
    let mut app = IdeDesktopApp::for_window();
    let before = host.local_time();
    let ctx = egui::Context::default();
    let _ = ctx.run(egui::RawInput::default(), |ctx| app.run_frame(ctx));
    let after = host.local_time();
    ([before, after], app.state.native.status_clock.clone())
}

#[test]
fn the_status_bar_and_programs_show_the_same_time() {
    let (times, status) = clocks();
    let shown = times.map(|(_, _, _, h, m, _)| format!("{h:02}:{m:02}"));
    assert!(shown.contains(&status), "{shown:?} {status}");
}

/// The time zone belongs to the process, so each zone gets its own.
#[cfg(unix)]
#[test]
fn the_clock_follows_the_computer_s_time_zone() {
    if std::env::var_os(CHILD).is_some() {
        let ([(_, _, _, h, m, s), _], status) = clocks();
        println!("\nCLOCK {} {status}", h * 3600 + m * 60 + s as i64);
        return;
    }
    let utc = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64
    };
    // Zones without daylight saving, so the offsets are fixed.
    for (zone, minutes) in [
        ("UTC", 0),
        ("Africa/Johannesburg", 120),
        ("Asia/Kolkata", 330),
    ] {
        let started = utc();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "--nocapture"])
            .arg("app::clock_tests::the_clock_follows_the_computer_s_time_zone")
            .env(CHILD, "1")
            .env("TZ", zone)
            .output()
            .unwrap();
        let took = utc() - started;
        let text = String::from_utf8_lossy(&output.stdout);
        let line = text
            .lines()
            .find_map(|line| line.strip_prefix("CLOCK "))
            .unwrap_or_else(|| panic!("{text}\n{}", String::from_utf8_lossy(&output.stderr)));
        let (seconds, status) = line.split_once(' ').unwrap();
        let expected = (started + minutes * 60).rem_euclid(86400);
        let late = (seconds.parse::<i64>().unwrap() - expected).rem_euclid(86400);
        assert!(
            late <= took,
            "{zone}: {line}, expected second {expected} of the day"
        );
        let shown = |second: i64| format!("{:02}:{:02}", second / 3600 % 24, second / 60 % 60);
        assert!(
            (0..=took).any(|t| shown(expected + t) == status),
            "{zone}: status bar {status}, expected {}",
            shown(expected)
        );
    }
}
