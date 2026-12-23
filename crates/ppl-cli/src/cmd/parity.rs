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
use std::time::Duration;

/// How often a match case is driven before it counts as differing.
pub const MATCH_ATTEMPTS: usize = 3;

/// Touch samples between the two ends of a swipe.
const SWIPE_MOVES: u16 = 10;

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
        /// Cases compared at the same time, each in its own process
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=8))]
        jobs: u8,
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

/// A program stored on both calculators before the first step.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Program {
    /// Its name in the Program Catalog: `A` to `Z` and digits, as `RUN`
    /// types it.
    pub name: String,
    /// The source itself, or `file`, relative to the case file.
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub file: Option<PathBuf>,
}

impl Program {
    fn text(&self, case_file: &Path) -> Result<String, String> {
        match (&self.source, &self.file) {
            (Some(source), None) => Ok(source.clone()),
            (None, Some(file)) => {
                let path = case_file.parent().unwrap_or(Path::new(".")).join(file);
                ppl_engine::source::Source::file(&path).map(|source| source.text)
            }
            _ => Err(format!(
                "program {}: give either `source` or `file`",
                self.name
            )),
        }
    }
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
    /// Programs stored on both calculators before the first step.
    #[serde(default, rename = "program")]
    pub programs: Vec<Program>,
    /// Steps (see [`parse_step`]), one after another; a screen is compared
    /// after each.
    pub steps: Vec<String>,
}

/// One step of a case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// A key, by physical key code.
    Key(u8),
    /// Several keys, one after another, with one comparison at the end.
    Keys(Vec<u8>),
    /// A key held down for a time.
    Hold(u8, Duration),
    /// A touch at a 320x240 screen position, lifted again.
    Touch(u16, u16),
    /// A touch that moves before it is lifted.
    Swipe((u16, u16), (u16, u16)),
    /// Nothing pressed for a time.
    Wait(Duration),
}

/// The keys that type `text`: Alpha and a letter key for `A` to `Z`, and the
/// key itself for digits and `+ - * / . ,`.
fn typing_keys(text: &str) -> Option<Vec<u8>> {
    let mut keys = Vec::new();
    for c in text.chars() {
        if let Some(letter) = ppl_gui::parity::letter_key(c) {
            keys.push(ppl_gui::parity::key_code("ALPHA")?);
            keys.push(letter);
        } else {
            keys.push(ppl_gui::parity::key_code(c.encode_utf8(&mut [0; 4]))?);
        }
    }
    (!keys.is_empty()).then_some(keys)
}

/// `x,y` inside the screen.
fn point(text: &str) -> Option<(u16, u16)> {
    let (x, y) = text.split_once(',')?;
    let (x, y) = (x.trim().parse().ok()?, y.trim().parse().ok()?);
    (usize::from(x) < WIDTH && usize::from(y) < HEIGHT).then_some((x, y))
}

fn milliseconds(text: &str) -> Option<Duration> {
    let ms: u64 = text.trim().parse().ok()?;
    (1..=20_000)
        .contains(&ms)
        .then(|| Duration::from_millis(ms))
}

/// One step of a case:
/// - a key name (see `ppl_gui::parity::KEY_NAMES`);
/// - `F1`..`F6`, a touch on that softkey, or `TOUCH:x,y`;
/// - `SWIPE:x,y>x,y`, a touch that moves;
/// - `HOLD:key,ms`, a key held down;
/// - `TYPE:text`, the keys that type letters, digits and `+ - * / . ,`;
/// - `RUN:NAME`, the same followed by Enter;
/// - `WAIT:ms`, no input.
pub fn parse_step(text: &str) -> Option<Step> {
    if let Some(index) = text
        .strip_prefix('F')
        .and_then(|n| n.parse::<u16>().ok())
        .filter(|n| (1..=6).contains(n))
    {
        return Some(Step::Touch((index - 1) * 53 + 26, 230));
    }
    match text.split_once(':') {
        Some(("TOUCH", at)) => point(at).map(|(x, y)| Step::Touch(x, y)),
        Some(("SWIPE", path)) => {
            let (from, to) = path.split_once('>')?;
            Some(Step::Swipe(point(from)?, point(to)?))
        }
        Some(("HOLD", what)) => {
            let (key, ms) = what.rsplit_once(',')?;
            Some(Step::Hold(
                ppl_gui::parity::key_code(key.trim())?,
                milliseconds(ms)?,
            ))
        }
        Some(("TYPE", text)) => typing_keys(text).map(Step::Keys),
        Some(("RUN", name)) => {
            let mut keys = typing_keys(name)?;
            keys.push(ppl_gui::parity::key_code("ENTER")?);
            Some(Step::Keys(keys))
        }
        Some(("WAIT", ms)) => milliseconds(ms).map(Step::Wait),
        _ => ppl_gui::parity::key_code(text).map(Step::Key),
    }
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
        if let Some(name) = step.strip_prefix("RUN:")
            && !case.programs.iter().any(|p| p.name == name)
        {
            return Err(format!("case {}: no program named {name}", case.name));
        }
    }
    for (index, program) in case.programs.iter().enumerate() {
        let name = &program.name;
        let typable = name.starts_with(|c: char| c.is_ascii_uppercase())
            && name
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
        if !typable {
            return Err(format!(
                "case {}: program name {name:?} must be A-Z and digits, starting with a letter",
                case.name
            ));
        }
        if case.programs[..index].iter().any(|p| p.name == *name) {
            return Err(format!("case {}: two programs named {name}", case.name));
        }
        if program.source.is_some() == program.file.is_some() {
            return Err(format!(
                "case {}: program {name} needs either `source` or `file`",
                case.name
            ));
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
    /// How long the screen of a running program must hold still before it
    /// counts as waiting for input. Longer than Native's, because the guest
    /// draws more slowly.
    const RUNNING_QUIET: Duration = Duration::from_millis(1200);
    /// How long the firmware may take to store and compile one program.
    const IMPORT_LIMIT: Duration = Duration::from_secs(120);

    pub struct Firmware {
        session: LiveSession,
        cancel: Cancellation,
        request: u64,
        /// A program waiting for input never leaves the UI idle.
        may_run_programs: bool,
    }

    /// Stores the programs in `profile`, a calculator image that is not
    /// running, compiled as the firmware compiles them.
    ///
    /// A source file put there directly shows in the Program Catalog but its
    /// exports stay unknown at Home until the calculator checks it. So the
    /// firmware's own `Programs(name):=` stores each one on a throwaway
    /// calculator in `staging`, and the files it wrote are copied.
    ///
    /// That takes the firmware some ten seconds, so the files are kept in the
    /// temporary directory, named after everything they depend on.
    pub fn install(
        options: &ppl_engine::firmware::Options,
        init: &Path,
        staging: &Path,
        profile: &Path,
        programs: &[(String, String)],
    ) -> Result<(), String> {
        let elf = options.firmware.as_ref().ok_or("no firmware")?;
        let elf = std::fs::read(elf).map_err(|e| format!("{}: {e}", elf.display()))?;
        let firmware = ppl_compat::sha256_hex(&elf);
        let cache = std::env::temp_dir().join("ppl-parity-programs");
        let cached = |name: &str, source: &str| {
            let key = format!("{firmware}\0{name}\0{source}");
            cache.join(ppl_compat::sha256_hex(key.as_bytes()))
        };
        let into = |name: &str| profile.join(format!("C/DATA/{name}.hpprgm"));
        if programs
            .iter()
            .all(|(name, source)| std::fs::copy(cached(name, source), into(name)).is_ok())
        {
            return Ok(());
        }
        ppl_engine::live::copy_profile(init, staging)?;
        let cancel = Cancellation::default();
        let mut session = LiveSession::spawn(options, staging, &cancel)?;
        for (index, (name, source)) in programs.iter().enumerate() {
            let request = index as u64 + 1;
            let command = Command::Import {
                request,
                name: name.clone(),
                source: source.clone(),
            };
            let stored = session.request(request, &command, IMPORT_LIMIT, &cancel)?;
            if !stored.success {
                return Err(format!("program {name} was not stored: {}", stored.message));
            }
        }
        // Off, so that everything the firmware holds back is written.
        session.power_down(Duration::from_secs(20), &cancel)?;
        session.finish();
        std::fs::create_dir_all(&cache).map_err(|e| format!("{}: {e}", cache.display()))?;
        for (name, source) in programs {
            let stored = staging.join(format!("C/DATA/{name}.hpprgm"));
            std::fs::copy(&stored, into(name)).map_err(|e| format!("{}: {e}", stored.display()))?;
            // Another job may be writing the same file: complete it aside,
            // then rename it into place.
            let kept = cached(name, source);
            let aside = kept.with_extension(std::process::id().to_string());
            std::fs::copy(&stored, &aside)
                .and_then(|_| std::fs::rename(&aside, &kept))
                .map_err(|e| format!("{}: {e}", kept.display()))?;
        }
        std::fs::remove_dir_all(staging).map_err(|e| format!("{}: {e}", staging.display()))
    }

    impl Firmware {
        /// Boots the firmware on `profile`, a scratch copy of initialised
        /// storage that this run owns.
        pub fn start(
            options: &ppl_engine::firmware::Options,
            profile: &Path,
            may_run_programs: bool,
        ) -> Result<Self, String> {
            let cancel = Cancellation::default();
            let session = LiveSession::spawn_without_loaders(options, profile, &cancel)?;
            let mut firmware = Self {
                session,
                cancel,
                request: 1,
                may_run_programs,
            };
            firmware.settle()?;
            Ok(firmware)
        }

        /// Touch down, samples on the way and touch up, as the window sends
        /// them.
        pub fn drag(&mut self, from: (u16, u16), to: (u16, u16), moves: u16) -> Result<(), String> {
            let between = |a: u16, b: u16, step: u16| {
                let part = f32::from(step) / f32::from(moves.max(1));
                (f32::from(a) + (f32::from(b) - f32::from(a)) * part).round() as u16
            };
            let samples = std::iter::once((1, from))
                .chain((1..=moves.max(1)).map(|step| {
                    let x = between(from.0, to.0, step);
                    (2, (x, between(from.1, to.1, step)))
                }))
                .chain(std::iter::once((8, to)));
            for (status, (x, y)) in samples {
                self.session.send(&Command::Touch { status, x, y })?;
                std::thread::sleep(Duration::from_millis(40));
            }
            std::thread::sleep(Duration::from_millis(60));
            self.settle()
        }

        pub fn press(&mut self, device_code: u16) -> Result<(), String> {
            self.hold(device_code, Duration::ZERO)
        }

        pub fn hold(&mut self, device_code: u16, time: Duration) -> Result<(), String> {
            for down in [true, false] {
                self.session.send(&Command::Key {
                    code: device_code,
                    down,
                })?;
                if down {
                    std::thread::sleep(time);
                }
            }
            // The key must have been taken before "idle" means anything.
            std::thread::sleep(Duration::from_millis(60));
            self.settle()
        }

        fn current_frame(&mut self) -> Result<Option<Vec<u32>>, String> {
            self.session.send(&Command::FrameRequest)?;
            std::thread::sleep(Duration::from_millis(50));
            Ok(self.session.frame())
        }

        /// Waits until the firmware took every key and its UI waits again. A
        /// program that waits for input keeps the UI busy; its screen must
        /// then hold still for [`RUNNING_QUIET`].
        fn settle(&mut self) -> Result<(), String> {
            let deadline = Instant::now() + Duration::from_secs(30);
            let mut idle = 0;
            let mut still: Option<(Vec<u32>, Instant)> = None;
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
                    let taken =
                        zero("queued_keys") && zero("input_pending") && zero("touch_pending");
                    if self.may_run_programs && taken {
                        if let Some(frame) = self.current_frame()? {
                            match &still {
                                Some((last, since)) if *last == frame => {
                                    if since.elapsed() >= RUNNING_QUIET {
                                        return Ok(());
                                    }
                                }
                                _ => still = Some((frame, Instant::now())),
                            }
                        }
                    } else {
                        still = None;
                    }
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Err("the firmware did not become idle within 30 seconds".into())
        }

        /// The screen in each cursor blink phase: one frame when nothing
        /// blinks, two when a cursor does. Frames are compared outside the
        /// mask, so a clock minute passing is not a phase. A phase equal to
        /// `native` ends the watch: another phase could not change that the
        /// screens are equal.
        pub fn phases(
            &mut self,
            mask: &[bool],
            native: Option<&[u32]>,
        ) -> Result<Vec<Vec<u32>>, String> {
            let same = |a: &[u32], b: &[u32]| super::compare(a, b, mask).exact;
            let mut phases: Vec<Vec<u32>> = Vec::new();
            let mut candidate: Option<Vec<u32>> = None;
            let started = Instant::now();
            let trace = std::env::var_os("PPL_PARITY_TRACE").is_some();
            let deadline = started + BLINK_WINDOW;
            while Instant::now() < deadline && phases.len() < 2 {
                let Some(frame) = self.current_frame()? else {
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
                    let equal = native.is_some_and(|native| same(native, &frame));
                    phases.push(frame.clone());
                    if equal {
                        break;
                    }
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
    case_file: &Path,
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
    if !case.programs.is_empty() {
        let mut programs = Vec::new();
        for program in &case.programs {
            let source = program.text(case_file)?;
            native.install_program(&program.name, &source)?;
            programs.push((program.name.clone(), source));
        }
        let staging = dir.join("firmware-staging");
        firmware::install(options, init, &staging, &firmware_profile, &programs)?;
    }
    let mut reference =
        firmware::Firmware::start(options, &firmware_profile, !case.programs.is_empty())?;

    let device = |code: u8| ppl_gui::parity::device_code(code).expect("every key has a scan code");
    let mut steps = Vec::new();
    let keys = std::iter::once("start".to_string()).chain(case.steps.iter().cloned());
    let driven = (|| -> Result<(), String> {
        for (index, key) in keys.enumerate() {
            if index > 0 {
                match parse_step(&key).expect("validated when parsed") {
                    Step::Key(code) => {
                        native.press(code);
                        reference.press(device(code))?;
                    }
                    Step::Keys(codes) => {
                        for code in codes {
                            native.press(code);
                            reference.press(device(code))?;
                        }
                    }
                    Step::Hold(code, time) => {
                        native.hold(code, time);
                        reference.hold(device(code), time)?;
                    }
                    Step::Touch(x, y) => {
                        native.touch(x, y);
                        reference.drag((x, y), (x, y), 1)?;
                    }
                    Step::Swipe(from, to) => {
                        native.drag(from, to, SWIPE_MOVES);
                        reference.drag(from, to, SWIPE_MOVES)?;
                    }
                    // Both calculators run during the same time.
                    Step::Wait(time) => native.wait(time),
                }
            }
            let label = key
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect::<String>();
            let stem = dir.join(format!("{index:02}-{label}"));
            let native_frame = native.frame();
            let native_pixels = match &native_frame {
                NativeFrame::Pixels(pixels) => Some(pixels.as_slice()),
                NativeFrame::Widgets(_) => None,
            };
            let phases = reference.phases(mask, native_pixels)?;
            for (phase, pixels) in phases.iter().enumerate() {
                let suffix = if phase == 0 {
                    "firmware"
                } else {
                    "firmware-blink"
                };
                save_png(&stem.with_extension(format!("{suffix}.png")), pixels)?;
            }
            let report = match native_frame {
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
fn output_directory(out: Option<PathBuf>) -> Result<PathBuf, String> {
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
    out.canonicalize()
        .map_err(|e| format!("{}: {e}", out.display()))
}

fn write_summary(out: &Path, cases: &serde_json::Value) -> Result<(), String> {
    let summary = serde_json::json!({
        "tool": ppl_engine::tool_identity(),
        "reference": "local-firmware",
        "masked": MASKED.iter().map(|(name, rect)| serde_json::json!({"name": name, "rect": rect})).collect::<Vec<_>>(),
        "cases": cases,
    });
    let path = out.join("summary.json");
    std::fs::write(&path, serde_json::to_string_pretty(&summary).unwrap())
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Runs each case in a process of its own, `jobs` at a time: a case points
/// the process's `HOME` and profiles at its scratch directory, so two cases
/// cannot share one process. The results land where a serial run puts them.
#[cfg(unix)]
fn run_parallel(files: &[PathBuf], out: &Path, jobs: usize) -> Result<bool, String> {
    use std::sync::Mutex;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let work = out.join("jobs");
    std::fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let next = Mutex::new(files.iter().enumerate());
    let done: Mutex<Vec<(usize, serde_json::Value, bool)>> = Mutex::default();
    let one = |index: usize, file: &Path| -> Result<(serde_json::Value, bool), String> {
        let dir = work.join(index.to_string());
        let output = std::process::Command::new(&exe)
            .args(["parity", "run"])
            .arg(file)
            .arg("--out")
            .arg(&dir)
            .output()
            .map_err(|e| format!("{}: {e}", exe.display()))?;
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            if !line.starts_with("results: ") {
                println!("{line}");
            }
        }
        let summary = std::fs::read_to_string(dir.join("summary.json"))
            .map_err(|e| format!("{}: no summary: {e}", file.display()))?;
        let summary: serde_json::Value =
            serde_json::from_str(&summary).map_err(|e| e.to_string())?;
        let name = summary["cases"][0]["name"].as_str().unwrap_or_default();
        for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let kept = entry.file_name();
            let kept = kept.to_string_lossy();
            if kept == name || kept.starts_with(&format!("{name}.attempt-")) {
                std::fs::rename(entry.path(), out.join(&*kept)).map_err(|e| e.to_string())?;
            }
        }
        Ok((summary["cases"][0].clone(), output.status.success()))
    };
    std::thread::scope(|scope| {
        for _ in 0..jobs {
            scope.spawn(|| {
                loop {
                    let Some((index, file)) = next.lock().unwrap().next() else {
                        return;
                    };
                    let (case, ok) = one(index, file).unwrap_or_else(|error| {
                        println!("{:<8} {:<28} {error}", "ERROR", file.display());
                        let case = serde_json::json!({
                            "name": file.display().to_string(),
                            "as_expected": false,
                            "error": error,
                        });
                        (case, false)
                    });
                    done.lock().unwrap().push((index, case, ok));
                }
            });
        }
    });
    let _ = std::fs::remove_dir_all(&work);
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|(index, ..)| *index);
    let all = done.iter().all(|(.., ok)| *ok);
    let cases = done.into_iter().map(|(_, case, _)| case).collect();
    write_summary(out, &cases)?;
    println!("results: {}", out.display());
    Ok(all)
}

#[cfg(unix)]
fn run_cases(inputs: &[PathBuf], out: Option<PathBuf>, jobs: usize) -> Result<bool, String> {
    let files = case_files(inputs)?;
    let mut cases = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        cases.push(parse_case(&text).map_err(|e| format!("{}: {e}", file.display()))?);
    }
    if jobs > 1 && files.len() > 1 {
        return run_parallel(&files, &output_directory(out)?, jobs);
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
    let out = output_directory(out)?;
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
    for (case, file) in cases.iter().zip(&files) {
        // The firmware's screen varies between runs of the same keys: an
        // emptied line was seen left with a caret that did not blink, where
        // most runs showed none. Native is deterministic, so a match case
        // that differs is driven again, and each attempt is reported.
        let mut attempt = 1;
        let outcome = loop {
            let outcome = run_case(case, file, &options, &out, &mask);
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
    write_summary(&out, &serde_json::to_value(&reports).unwrap())?;
    println!("results: {}", out.display());
    Ok(all)
}

pub fn run(o: ParityOpts) -> u8 {
    let ParityAction::Run { cases, out, jobs } = o.action;
    #[cfg(unix)]
    {
        match run_cases(&cases, out, usize::from(jobs)) {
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
        let _ = (cases, out, jobs);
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
    fn a_program_has_one_source_and_a_name_that_can_be_typed() {
        let case = |program: &str, step: &str| {
            parse_case(&format!(
                "name = \"p\"\nsteps = [\"{step}\"]\n[[program]]\n{program}\n"
            ))
        };
        let good = case(
            "name = \"HI2\"\nsource = \"EXPORT HI2() BEGIN END;\"",
            "RUN:HI2",
        )
        .unwrap();
        assert_eq!(
            good.programs[0].text(Path::new("x.toml")).unwrap(),
            "EXPORT HI2() BEGIN END;"
        );
        for (program, step, problem) in [
            ("name = \"HI\"", "ESC", "either `source` or `file`"),
            (
                "name = \"HI\"\nsource = \"\"\nfile = \"a.ppl\"",
                "ESC",
                "either `source` or `file`",
            ),
            ("name = \"hi\"\nsource = \"\"", "ESC", "must be A-Z"),
            ("name = \"2A\"\nsource = \"\"", "ESC", "must be A-Z"),
            (
                "name = \"HI\"\nsource = \"\"",
                "RUN:HO",
                "no program named HO",
            ),
        ] {
            let error = case(program, step).unwrap_err();
            assert!(error.contains(problem), "{program}: {error}");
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
        assert_eq!(
            parse_step("SWIPE:10,200>10,40"),
            Some(Step::Swipe((10, 200), (10, 40)))
        );
        assert_eq!(
            parse_step("HOLD:DOWN,1500"),
            Some(Step::Hold(12, Duration::from_millis(1500)))
        );
        assert_eq!(
            parse_step("WAIT:250"),
            Some(Step::Wait(Duration::from_millis(250)))
        );
        // Alpha before each letter, digits as they are, Enter after RUN.
        assert_eq!(
            parse_step("TYPE:AB1"),
            Some(Step::Keys(vec![36, 14, 36, 15, 42]))
        );
        assert_eq!(parse_step("RUN:A1"), Some(Step::Keys(vec![36, 14, 42, 30])));
        for bad in [
            "F0",
            "F7",
            "TOUCH:1",
            "TOUCH:0,240",
            "TOUCH:a,b",
            "",
            "SWIPE:1,2",
            "SWIPE:1,2>320,2",
            "HOLD:DOWN",
            "HOLD:NOPE,10",
            "WAIT:0",
            "WAIT:20001",
            "TYPE:",
            "TYPE:a b",
            "RUN:",
        ] {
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
