//! `ppl parity`: the same keys on Native PPL and on the G1 firmware, with
//! the two 320x240 screens compared exactly after every key.
//!
//! The firmware is the reference; its frames are local firmware output, not
//! evidence from a physical calculator. Only the clock and the battery are
//! masked, because they follow the host's time and power. The blinking
//! cursor is not masked: the firmware screen is taken in each blink phase
//! and the Native screen must equal one of them.
//!
//! A run never touches the user's profile: it makes one scratch directory,
//! points `HOME`, the XDG directories and both calculator profiles into it,
//! and refuses to start if that directory lies inside a real profile.
// Without the firmware engine (Windows) only the case format, the mask and
// the comparison are built and tested; nothing drives them.
#![cfg_attr(not(unix), allow(dead_code))]

use super::common::exit;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// How often a match case is driven before it counts as differing.
pub const MATCH_ATTEMPTS: usize = 3;

pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 240;

/// The only regions ignored, as inclusive `[x0, y0, x1, y1]`. Measured on
/// firmware 2.4.2 Home frames: the clock digits lie in x 282..=309, y 1..=7
/// and the battery in x 312..=318, y 1..=16. The angle indicator between
/// them (x 300..=309, y 11..=16) is calculator state and is compared.
pub const MASKED: [(&str, [usize; 4]); 2] =
    [("clock", [280, 0, 310, 8]), ("battery", [311, 0, 319, 17])];

#[derive(Debug, clap::Args)]
pub struct ParityOpts {
    #[command(subcommand)]
    pub action: ParityAction,
}

#[derive(Debug, clap::Subcommand)]
pub enum ParityAction {
    /// Run key scripts on both engines and compare every screen
    Run {
        /// Case files or directories of `*.toml` cases (default: tests/parity)
        cases: Vec<PathBuf>,
        /// Where frames and the summary go (default: artifacts/parity/<time>)
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Expect {
    /// Every screen is equal.
    #[default]
    Match,
    /// A known difference: the case must still differ.
    Gap,
}

/// One key script.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub name: String,
    #[serde(default)]
    pub expect: Expect,
    /// Why a `gap` case differs, in words a reader of the gap list needs.
    #[serde(default)]
    pub reason: String,
    /// Steps (see [`parse_step`]), one after another; a screen is compared
    /// after each.
    pub steps: Vec<String>,
}

/// One step of a case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// A key, by physical key code.
    Key(u8),
    /// A touch at a 320x240 screen position, lifted again.
    Touch(u16, u16),
}

/// A key name (see `ppl_gui::parity::KEY_NAMES`), `F1`..`F6` for a touch on
/// that softkey, or `TOUCH:x,y`.
pub fn parse_step(text: &str) -> Option<Step> {
    if let Some(index) = text
        .strip_prefix('F')
        .and_then(|n| n.parse::<u16>().ok())
        .filter(|n| (1..=6).contains(n))
    {
        return Some(Step::Touch((index - 1) * 53 + 26, 230));
    }
    if let Some((x, y)) = text.strip_prefix("TOUCH:").and_then(|p| p.split_once(',')) {
        let (x, y) = (x.trim().parse().ok()?, y.trim().parse().ok()?);
        return (usize::from(x) < WIDTH && usize::from(y) < HEIGHT).then_some(Step::Touch(x, y));
    }
    ppl_gui::parity::key_code(text).map(Step::Key)
}

pub fn parse_case(text: &str) -> Result<Case, String> {
    let case: Case = toml::from_str(text).map_err(|e| e.to_string())?;
    if case.name.is_empty()
        || !case
            .name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!(
            "case name {:?} must be letters, digits, '-' or '_'",
            case.name
        ));
    }
    if case.steps.is_empty() {
        return Err(format!("case {} has no steps", case.name));
    }
    for step in &case.steps {
        if parse_step(step).is_none() {
            return Err(format!("case {}: unknown step {step:?}", case.name));
        }
    }
    match case.expect {
        Expect::Gap if case.reason.trim().is_empty() => {
            Err(format!("case {}: a gap needs a reason", case.name))
        }
        Expect::Match if !case.reason.trim().is_empty() => Err(format!(
            "case {}: a reason belongs to a gap, not to a match",
            case.name
        )),
        _ => Ok(case),
    }
}

/// The mask as one flag per pixel: true is ignored.
pub fn mask() -> Vec<bool> {
    let mut mask = vec![false; WIDTH * HEIGHT];
    for (_, [x0, y0, x1, y1]) in MASKED {
        for y in y0..=y1 {
            for x in x0..=x1 {
                mask[y * WIDTH + x] = true;
            }
        }
    }
    mask
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Comparison {
    /// No pixel differs outside the mask.
    pub exact: bool,
    pub changed: usize,
    /// Inclusive bounds of the changed pixels: `[x0, y0, x1, y1]`.
    pub bbox: Option<[usize; 4]>,
}

/// Exact comparison of two screens outside the mask (colour only).
pub fn compare(actual: &[u32], reference: &[u32], mask: &[bool]) -> Comparison {
    assert_eq!(actual.len(), WIDTH * HEIGHT);
    assert_eq!(reference.len(), WIDTH * HEIGHT);
    assert_eq!(mask.len(), WIDTH * HEIGHT);
    let mut changed = 0;
    let mut bbox: Option<[usize; 4]> = None;
    for (index, (a, r)) in actual.iter().zip(reference).enumerate() {
        if mask[index] || (a & 0x00ff_ffff) == (r & 0x00ff_ffff) {
            continue;
        }
        changed += 1;
        let (x, y) = (index % WIDTH, index / WIDTH);
        bbox = Some(match bbox {
            None => [x, y, x, y],
            Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
        });
    }
    Comparison {
        exact: changed == 0,
        changed,
        bbox,
    }
}

/// Refuses a scratch directory inside a real profile. `home` is the user's
/// real home directory.
pub fn isolation_guard(scratch: &Path, home: &Path) -> Result<(), String> {
    let protected = [
        home.join(".config/hp-prime-emulator"),
        home.join(".local/share/hp-prime-emulator"),
        home.join("Library/Application Support"),
    ];
    for real in protected {
        if scratch.starts_with(&real) {
            return Err(format!(
                "{} is inside the real profile {}; choose another --out",
                scratch.display(),
                real.display()
            ));
        }
    }
    if scratch == home {
        return Err("the scratch directory is the home directory itself".into());
    }
    Ok(())
}

fn case_files(inputs: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let inputs = if inputs.is_empty() {
        vec![PathBuf::from("tests/parity")]
    } else {
        inputs.to_vec()
    };
    let mut files = Vec::new();
    for input in inputs {
        if input.is_dir() {
            let mut found: Vec<_> = std::fs::read_dir(&input)
                .map_err(|e| format!("{}: {e}", input.display()))?
                .filter_map(|entry| entry.ok().map(|e| e.path()))
                .filter(|path| path.extension().is_some_and(|e| e == "toml"))
                .collect();
            found.sort();
            files.extend(found);
        } else {
            files.push(input);
        }
    }
    if files.is_empty() {
        return Err("no parity cases found".into());
    }
    Ok(files)
}

fn save_png(path: &Path, pixels: &[u32]) -> Result<(), String> {
    ppl_graphics::grob_from_pixels(WIDTH, HEIGHT, pixels)
        .save_png(path)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The reference dimmed, with every differing pixel in magenta and the
/// masked regions in grey.
fn diff_image(actual: &[u32], reference: &[u32], mask: &[bool]) -> Vec<u32> {
    ppl_graphics::diff_pixels(
        actual,
        reference,
        Some(mask),
        ppl_graphics::PixelMatch::Exact,
    )
}

#[derive(Debug, Serialize)]
struct StepReport {
    index: usize,
    key: String,
    /// `exact`, `differs` or `not_comparable`.
    verdict: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    comparison: Option<Comparison>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

#[derive(Debug, Serialize)]
struct CaseReport {
    name: String,
    expect: Expect,
    #[serde(skip_serializing_if = "String::is_empty")]
    reason: String,
    /// Every step was exact.
    matches: bool,
    /// The case is as expected: a match that matches, or a gap that differs.
    as_expected: bool,
    steps: Vec<StepReport>,
    /// How many times the case was driven; more than one only for a match
    /// case whose earlier attempts differed.
    attempts: usize,
    /// Why the case could not be driven to its end.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[cfg(unix)]
mod firmware {
    use super::{HEIGHT, WIDTH};
    use ppl_engine::Cancellation;
    use ppl_engine::live::LiveSession;
    use ppl_engine::session::Command;
    use std::path::Path;
    use std::time::{Duration, Instant};

    /// How long a screen is watched for a second cursor phase.
    const BLINK_WINDOW: Duration = Duration::from_millis(2600);

    pub struct Firmware {
        session: LiveSession,
        cancel: Cancellation,
        request: u64,
    }

    impl Firmware {
        /// Boots the firmware on `profile`, a scratch copy of initialised
        /// storage that this run owns.
        pub fn start(
            options: &ppl_engine::firmware::Options,
            profile: &Path,
        ) -> Result<Self, String> {
            let cancel = Cancellation::default();
            let session = LiveSession::spawn(options, profile, &cancel)?;
            let mut firmware = Self {
                session,
                cancel,
                request: 1,
            };
            firmware.settle()?;
            Ok(firmware)
        }

        /// Touch down, one sample and touch up, as the window sends them.
        pub fn touch(&mut self, x: u16, y: u16) -> Result<(), String> {
            for status in [1, 2, 8] {
                self.session.send(&Command::Touch { status, x, y })?;
                std::thread::sleep(Duration::from_millis(40));
            }
            std::thread::sleep(Duration::from_millis(60));
            self.settle()
        }

        pub fn press(&mut self, device_code: u16) -> Result<(), String> {
            for down in [true, false] {
                self.session.send(&Command::Key {
                    code: device_code,
                    down,
                })?;
            }
            // The key must have been taken before "idle" means anything.
            std::thread::sleep(Duration::from_millis(60));
            self.settle()
        }

        /// Waits until the firmware took every key and its UI waits again.
        fn settle(&mut self) -> Result<(), String> {
            let deadline = Instant::now() + Duration::from_secs(30);
            let mut idle = 0;
            while Instant::now() < deadline {
                self.request += 1;
                let report =
                    self.session
                        .inspect(self.request, Duration::from_secs(10), &self.cancel)?;
                let r = &report.resources;
                let zero = |key: &str| r[key].as_u64().unwrap_or(0) == 0;
                let yes = |key: &str| r[key].as_bool().unwrap_or(false);
                if zero("typing_pending")
                    && zero("queued_keys")
                    && zero("input_pending")
                    && zero("touch_pending")
                    && yes("pump_parked")
                    && yes("main_ui_idle")
                {
                    idle += 1;
                    if idle >= 2 {
                        return Ok(());
                    }
                } else {
                    idle = 0;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Err("the firmware did not become idle within 30 seconds".into())
        }

        /// The screen in each cursor blink phase: one frame when nothing
        /// blinks, two when a cursor does. Frames are compared outside the
        /// mask, so a clock minute passing is not a phase.
        pub fn phases(&mut self, mask: &[bool]) -> Result<Vec<Vec<u32>>, String> {
            let same = |a: &[u32], b: &[u32]| super::compare(a, b, mask).exact;
            let mut phases: Vec<Vec<u32>> = Vec::new();
            let mut candidate: Option<Vec<u32>> = None;
            let started = Instant::now();
            let trace = std::env::var_os("PPL_PARITY_TRACE").is_some();
            let deadline = started + BLINK_WINDOW;
            while Instant::now() < deadline && phases.len() < 2 {
                self.session.send(&Command::FrameRequest)?;
                std::thread::sleep(Duration::from_millis(50));
                let Some(frame) = self.session.frame() else {
                    continue;
                };
                if frame.len() != WIDTH * HEIGHT {
                    return Err(format!("firmware frame has {} pixels", frame.len()));
                }
                // A frame seen twice in a row is stable, not mid-update.
                if candidate.as_deref().is_some_and(|c| same(c, &frame))
                    && !phases.iter().any(|p| same(p, &frame))
                {
                    if trace {
                        eprintln!("phase {} after {:?}", phases.len(), started.elapsed());
                    }
                    phases.push(frame.clone());
                }
                candidate = Some(frame);
            }
            if phases.is_empty() {
                return Err("the firmware screen never held still".into());
            }
            Ok(phases)
        }

        /// Switches the calculator off and returns the helper's stderr.
        pub fn shut_down(mut self) -> String {
            let _ = self
                .session
                .power_down(Duration::from_secs(20), &self.cancel);
            self.session.finish()
        }

        /// Stops the helper at once and returns its stderr.
        pub fn abandon(self) -> String {
            self.session.finish()
        }
    }
}

#[cfg(unix)]
fn run_case(
    case: &Case,
    options: &ppl_engine::firmware::Options,
    out: &Path,
    mask: &[bool],
) -> Result<CaseReport, String> {
    use ppl_gui::parity::{NativeCalculator, NativeFrame};
    let dir = out.join(&case.name);
    // A second attempt starts from nothing, like the first.
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // Each case starts both calculators from fresh storage.
    let native_profile = dir.join("native-profile");
    // SAFETY: the command is single-threaded here; the calculator made below
    // is the first reader of the variable.
    unsafe { std::env::set_var("PPL_NATIVE_PROFILE", &native_profile) };
    let mut native = NativeCalculator::new();
    if !native.has_firmware_fonts() {
        return Err(
            "Native PPL has no firmware font resource (factory A, armfir.dat); its pixels cannot equal the firmware's"
                .into(),
        );
    }
    let firmware_profile = dir.join("firmware-profile");
    let init = options
        .init_data
        .as_ref()
        .ok_or("initialised firmware storage (init_data) is not configured")?;
    ppl_engine::live::copy_profile(init, &firmware_profile)?;
    let mut reference = firmware::Firmware::start(options, &firmware_profile)?;

    let mut steps = Vec::new();
    let keys = std::iter::once("start".to_string()).chain(case.steps.iter().cloned());
    let driven = (|| -> Result<(), String> {
        for (index, key) in keys.enumerate() {
            if index > 0 {
                match parse_step(&key).expect("validated when parsed") {
                    Step::Key(code) => {
                        let device =
                            ppl_gui::parity::device_code(code).expect("every key has a scan code");
                        native.press(code);
                        reference.press(device)?;
                    }
                    Step::Touch(x, y) => {
                        native.touch(x, y);
                        reference.touch(x, y)?;
                    }
                }
            }
            let label = key
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect::<String>();
            let stem = dir.join(format!("{index:02}-{label}"));
            let phases = reference.phases(mask)?;
            for (phase, pixels) in phases.iter().enumerate() {
                let suffix = if phase == 0 {
                    "firmware"
                } else {
                    "firmware-blink"
                };
                save_png(&stem.with_extension(format!("{suffix}.png")), pixels)?;
            }
            let report = match native.frame() {
                NativeFrame::Widgets(page) => StepReport {
                    index,
                    key,
                    verdict: "not_comparable",
                    comparison: None,
                    note: Some(format!(
                        "Native draws the {page} page with desktop widgets, not as a 320x240 screen"
                    )),
                },
                NativeFrame::Pixels(pixels) => {
                    save_png(&stem.with_extension("native.png"), &pixels)?;
                    let (best, comparison) = phases
                        .iter()
                        .map(|phase| (phase, compare(&pixels, phase, mask)))
                        .min_by_key(|(_, c)| c.changed)
                        .expect("at least one phase");
                    if !comparison.exact {
                        save_png(
                            &stem.with_extension("diff.png"),
                            &diff_image(&pixels, best, mask),
                        )?;
                    }
                    StepReport {
                        index,
                        key,
                        verdict: if comparison.exact { "exact" } else { "differs" },
                        comparison: Some(comparison),
                        note: None,
                    }
                }
            };
            steps.push(report);
        }
        Ok(())
    })();
    // The helper's own log stays with the case's screens, retries included.
    let stderr = if driven.is_ok() {
        reference.shut_down()
    } else {
        reference.abandon()
    };
    let stderr_log = dir.join("helper-stderr.log");
    std::fs::write(&stderr_log, stderr).map_err(|e| format!("{}: {e}", stderr_log.display()))?;
    driven?;
    let matches = steps.iter().all(|step| step.verdict == "exact");
    Ok(CaseReport {
        name: case.name.clone(),
        expect: case.expect,
        reason: case.reason.clone(),
        matches,
        as_expected: matches == (case.expect == Expect::Match),
        steps,
        attempts: 1,
        error: None,
    })
}

#[cfg(unix)]
fn run_cases(inputs: &[PathBuf], out: Option<PathBuf>) -> Result<bool, String> {
    let mut cases = Vec::new();
    for file in case_files(inputs)? {
        let text =
            std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        cases.push(parse_case(&text).map_err(|e| format!("{}: {e}", file.display()))?);
    }
    // The firmware as the user configured it, read before anything is redirected.
    let mut options = ppl_engine::checking::configured_firmware()
        .ok_or("the G1 firmware is not configured (see `ppl doctor --engine firmware`)")?;
    options.runner = Some(ppl_engine::firmware::discover_runner(
        options.runner.as_deref(),
    )?);
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("HOME is not set")?;
    let out = match out {
        Some(out) => out,
        None => {
            let seconds = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_secs();
            PathBuf::from("artifacts/parity").join(seconds.to_string())
        }
    };
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let out = out
        .canonicalize()
        .map_err(|e| format!("{}: {e}", out.display()))?;
    let real_home = home.canonicalize().unwrap_or(home);
    isolation_guard(&out, &real_home)?;
    let scratch_home = out.join("home");
    std::fs::create_dir_all(&scratch_home).map_err(|e| e.to_string())?;
    // SAFETY: nothing else runs in this process yet. From here on every
    // profile and preference path resolves inside the scratch directory, and
    // the firmware files are named explicitly instead of through the user's
    // configuration file.
    unsafe {
        std::env::set_var("HOME", &scratch_home);
        std::env::set_var("XDG_CONFIG_HOME", scratch_home.join(".config"));
        std::env::set_var("XDG_DATA_HOME", scratch_home.join(".local/share"));
        std::env::set_var("PPL_CONFIG", scratch_home.join("no-firmware.toml"));
        std::env::set_var("PPL_IDE_NO_DEVICE", "1");
        for (key, value) in [
            ("PPL_FIRMWARE_RUNNER", &options.runner),
            ("PPL_FIRMWARE", &options.firmware),
            ("PPL_OS_ROM", &options.os_rom),
            ("PPL_FACTORY_A", &options.factory_a),
            ("PPL_FIRMWARE_INIT_DATA", &options.init_data),
        ] {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
    let mask = mask();
    save_png(
        &out.join("mask.png"),
        &mask
            .iter()
            .map(|m| if *m { 0x00ff_ffff } else { 0 })
            .collect::<Vec<u32>>(),
    )?;
    let mut reports = Vec::new();
    for case in &cases {
        // The firmware's screen varies between runs of the same keys: an
        // emptied line was seen left with a caret that did not blink, where
        // most runs showed none. Native is deterministic, so a match case
        // that differs is driven again, and each attempt is reported.
        let mut attempt = 1;
        let outcome = loop {
            let outcome = run_case(case, &options, &out, &mask);
            let retry = case.expect == Expect::Match
                && attempt < MATCH_ATTEMPTS
                && outcome.as_ref().is_ok_and(|report| !report.matches);
            if !retry {
                break outcome;
            }
            // The frames of the attempt that differed are kept beside the
            // case, so a retried case can still be examined.
            let kept = out.join(format!("{}.attempt-{attempt}", case.name));
            let _ = std::fs::rename(out.join(&case.name), &kept);
            if let Ok(report) = &outcome {
                let steps: Vec<String> = report
                    .steps
                    .iter()
                    .filter(|step| step.verdict != "exact")
                    .map(|step| format!("{}:{}", step.index, step.key))
                    .collect();
                eprintln!(
                    "retry    {:<28} attempt {attempt} differed at {} (kept in {})",
                    case.name,
                    steps.join(", "),
                    kept.display()
                );
            }
            attempt += 1;
        };
        // A case that cannot be driven to its end fails by itself; the
        // others still run.
        let report = match outcome {
            Ok(mut report) => {
                report.attempts = attempt;
                report
            }
            Err(message) => {
                println!("{:<8} {:<28} {message}", "ERROR", case.name);
                reports.push(CaseReport {
                    name: case.name.clone(),
                    expect: case.expect,
                    reason: case.reason.clone(),
                    matches: false,
                    as_expected: false,
                    steps: Vec::new(),
                    attempts: attempt,
                    error: Some(message),
                });
                continue;
            }
        };
        let differing: Vec<String> = report
            .steps
            .iter()
            .filter(|step| step.verdict != "exact")
            .map(|step| match &step.comparison {
                Some(c) => format!("{}:{} ({} px)", step.index, step.key, c.changed),
                None => format!("{}:{} (not comparable)", step.index, step.key),
            })
            .collect();
        println!(
            "{:<8} {:<28} expect {:<5} {}",
            if report.as_expected { "ok" } else { "FAILED" },
            report.name,
            match report.expect {
                Expect::Match => "match",
                Expect::Gap => "gap",
            },
            if differing.is_empty() && report.attempts > 1 {
                format!("every screen exact (attempt {})", report.attempts)
            } else if differing.is_empty() {
                "every screen exact".to_string()
            } else {
                format!("differs at {}", differing.join(", "))
            }
        );
        reports.push(report);
    }
    let all = reports.iter().all(|report| report.as_expected);
    let summary = serde_json::json!({
        "tool": ppl_engine::tool_identity(),
        "reference": "local-firmware",
        "masked": MASKED.iter().map(|(name, rect)| serde_json::json!({"name": name, "rect": rect})).collect::<Vec<_>>(),
        "cases": reports,
    });
    let path = out.join("summary.json");
    std::fs::write(&path, serde_json::to_string_pretty(&summary).unwrap())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    println!("results: {}", out.display());
    Ok(all)
}

pub fn run(o: ParityOpts) -> u8 {
    let ParityAction::Run { cases, out } = o.action;
    #[cfg(unix)]
    {
        match run_cases(&cases, out) {
            Ok(true) => exit::OK,
            Ok(false) => exit::RUNTIME,
            Err(message) => {
                eprintln!("error: {message}");
                exit::IO
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (cases, out);
        eprintln!("error: ppl parity needs the G1 firmware engine, which requires Linux or macOS");
        exit::IO
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_case_names_its_keys_and_a_gap_explains_itself() {
        let case =
            parse_case("name = \"home-add\"\nsteps = [\"2\", \"+\", \"3\", \"ENTER\"]\n").unwrap();
        assert_eq!(case.expect, Expect::Match);
        assert_eq!(case.steps, ["2", "+", "3", "ENTER"]);
        let gap = parse_case(
            "name = \"x\"\nexpect = \"gap\"\nreason = \"softkeys differ\"\nsteps = [\"ESC\"]\n",
        )
        .unwrap();
        assert_eq!(gap.expect, Expect::Gap);
        for (text, problem) in [
            ("name = \"a b\"\nsteps = [\"ESC\"]\n", "letters"),
            ("name = \"a\"\nsteps = []\n", "no steps"),
            ("name = \"a\"\nsteps = [\"F7\"]\n", "unknown step"),
            ("name = \"a\"\nsteps = [\"TOUCH:320,0\"]\n", "unknown step"),
            (
                "name = \"a\"\nexpect = \"gap\"\nsteps = [\"ESC\"]\n",
                "needs a reason",
            ),
            (
                "name = \"a\"\nreason = \"why\"\nsteps = [\"ESC\"]\n",
                "belongs to a gap",
            ),
            (
                "name = \"a\"\nsteps = [\"ESC\"]\nmask = 1\n",
                "unknown field",
            ),
        ] {
            let error = parse_case(text).unwrap_err();
            assert!(error.contains(problem), "{text:?}: {error}");
        }
    }

    #[test]
    fn every_stored_case_parses_and_is_named_after_its_file() {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/parity");
        let files = case_files(&[directory]).unwrap();
        assert!(files.len() >= 8, "{} cases", files.len());
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            let case = parse_case(&text).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
            let stem = file.file_stem().unwrap().to_str().unwrap();
            assert_eq!(case.name, stem, "{}", file.display());
            // A known gap is recognisable from the file list alone.
            assert_eq!(
                case.expect == Expect::Gap,
                stem.starts_with("gap-"),
                "{}",
                file.display()
            );
        }
    }

    #[test]
    fn steps_are_keys_softkey_touches_or_touches() {
        assert_eq!(parse_step("ENTER"), Some(Step::Key(30)));
        assert_eq!(parse_step("F1"), Some(Step::Touch(26, 230)));
        assert_eq!(parse_step("F6"), Some(Step::Touch(291, 230)));
        assert_eq!(parse_step("TOUCH:10, 30"), Some(Step::Touch(10, 30)));
        assert_eq!(parse_step("TOUCH:319,239"), Some(Step::Touch(319, 239)));
        for bad in ["F0", "F7", "TOUCH:1", "TOUCH:0,240", "TOUCH:a,b", ""] {
            assert_eq!(parse_step(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_mask_covers_the_clock_and_the_battery_and_nothing_else() {
        let mask = mask();
        let masked = mask.iter().filter(|m| **m).count();
        assert_eq!(masked, 31 * 9 + 9 * 18);
        // Clock digits and battery as measured on the firmware.
        assert!(mask[WIDTH + 282] && mask[7 * WIDTH + 309]);
        assert!(mask[WIDTH + 312] && mask[16 * WIDTH + 318]);
        // The angle indicator, the title and the screen below are compared.
        assert!(!mask[11 * WIDTH + 304]);
        assert!(!mask[5 * WIDTH + 160]);
        assert!(!mask[20 * WIDTH]);
        assert!(!mask[9 * WIDTH + 300]);
    }

    #[test]
    fn comparison_is_exact_outside_the_mask_and_blind_inside_it() {
        let mask = mask();
        let reference = vec![0x00ab_cdef; WIDTH * HEIGHT];
        let mut actual = reference.clone();
        assert_eq!(
            compare(&actual, &reference, &mask),
            Comparison {
                exact: true,
                changed: 0,
                bbox: None
            }
        );
        // The unused top byte is not colour.
        actual[0] |= 0xff00_0000;
        assert!(compare(&actual, &reference, &mask).exact);
        // A change under the mask is not seen.
        actual[3 * WIDTH + 290] ^= 1;
        actual[10 * WIDTH + 315] ^= 1;
        assert!(compare(&actual, &reference, &mask).exact);
        // One pixel outside it is.
        actual[100 * WIDTH + 7] ^= 1;
        actual[120 * WIDTH + 30] ^= 0x0001_0000;
        let c = compare(&actual, &reference, &mask);
        assert_eq!((c.exact, c.changed), (false, 2));
        assert_eq!(c.bbox, Some([7, 100, 30, 120]));
        let diff = diff_image(&actual, &reference, &mask);
        assert_eq!(diff[100 * WIDTH + 7], 0x00ff_00ff);
        assert_eq!(diff[3 * WIDTH + 290], 0x0080_8080);
    }

    #[test]
    fn a_scratch_directory_inside_a_real_profile_is_refused() {
        let home = Path::new("/Users/someone");
        for inside in [
            "/Users/someone/.config/hp-prime-emulator/parity",
            "/Users/someone/.local/share/hp-prime-emulator",
            "/Users/someone/Library/Application Support/hp-prime-calculator",
            "/Users/someone",
        ] {
            assert!(
                isolation_guard(Path::new(inside), home).is_err(),
                "{inside}"
            );
        }
        for outside in [
            "/Users/someone/project/artifacts/parity/1",
            "/tmp/parity",
            "/Users/someone/.config/other",
        ] {
            assert!(
                isolation_guard(Path::new(outside), home).is_ok(),
                "{outside}"
            );
        }
    }
}
