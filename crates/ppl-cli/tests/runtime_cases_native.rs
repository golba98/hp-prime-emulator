//! Every stored runtime case (`tests/runtime`, `tests/runtime-m14`) on the
//! Native engine.
//!
//! The expectations were recorded from the G1 firmware and are only read
//! here. `tests/runtime/native-known-differences.toml` lists the cases that
//! Native does not meet yet: a case that is not listed must pass, and a
//! listed case that passes fails the test until its entry is removed.
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use ppl_graphics::Grob;
use ppl_vm::host::{MouseContact, MouseKind, MouseState, Touch};
use ppl_vm::{
    Dialog, DialogResult, ErrorKind, Host, Limits, RuntimeError, SessionContext, SourceIdentity,
};
use serde::Deserialize;

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The parts of a case that say what to run and what must come out. The
/// schema is checked by prime-emulator's own `app_suite` test.
#[derive(Deserialize)]
struct Case {
    id: String,
    category: String,
    program: PathBuf,
    entry: String,
    #[serde(default)]
    args: Option<String>,
    #[serde(default)]
    runtime_keys: Option<String>,
    #[serde(default)]
    repeat: Option<usize>,
    expect: Expect,
    #[serde(default)]
    checkpoint: Vec<Checkpoint>,
}

#[derive(Deserialize)]
struct Expect {
    outcome: String,
    return_display: Option<String>,
    return_sequence: Option<Vec<String>>,
    output: Option<Vec<String>>,
    error_message: Option<String>,
    compile_error_at: Option<[u32; 2]>,
}

#[derive(Deserialize)]
struct Checkpoint {
    label: String,
    reference: PathBuf,
    nondeterministic: Option<String>,
    mask: Option<PathBuf>,
}

#[derive(Deserialize)]
struct KnownDifferences {
    #[serde(default)]
    difference: Vec<KnownDifference>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KnownDifference {
    suite: String,
    case: String,
    reason: String,
}

enum Input {
    /// Capture the screen under this label, after the program ran this long.
    Capture(String, f64),
    Key(i64),
    Touch(i64, i64),
}

/// The case's input script: the item forms these cases use.
fn script(text: &str) -> VecDeque<Input> {
    text.split(',')
        .map(|item| {
            if let Some(label) = item.strip_prefix("SNAP:") {
                Input::Capture(label.into(), 0.0)
            } else if let Some(ms) = item.strip_prefix("DELAY:") {
                Input::Capture(item.into(), ms.parse().unwrap())
            } else if let Some(at) = item.strip_prefix("TAP:") {
                let (x, y) = at.split_once(':').unwrap();
                Input::Touch(x.parse().unwrap(), y.parse().unwrap())
            } else {
                let code = ppl_gui::parity::key_code(item);
                Input::Key(i64::from(code.unwrap_or_else(|| panic!("key {item}"))))
            }
        })
        .collect()
}

#[derive(Default)]
struct Observed {
    input: VecDeque<Input>,
    /// Virtual time, and when the next capture's delay began.
    clock_ms: f64,
    since_ms: f64,
    screen: Option<Grob>,
    captures: BTreeMap<String, Grob>,
    output: Vec<String>,
}

impl Observed {
    /// Takes the captures that are due. A program that blocks lets all the
    /// time pass that the script asks for.
    fn advance(&mut self, blocked: bool) {
        while let Some(Input::Capture(label, delay)) = self.input.front() {
            let due = self.since_ms + delay;
            if self.clock_ms < due {
                if !blocked {
                    return;
                }
                self.clock_ms = due;
            }
            if let Some(screen) = &self.screen {
                self.captures.insert(label.clone(), screen.clone());
            }
            self.since_ms = self.clock_ms;
            self.input.pop_front();
        }
    }
    fn take_touch(&mut self) -> Option<Touch> {
        let next = self.input.iter().find(|i| !matches!(i, Input::Capture(..)));
        let Some(&Input::Touch(x, y)) = next else {
            return None;
        };
        self.advance(true);
        self.input.pop_front();
        Some(Touch { x, y })
    }
}

struct ScriptHost(Arc<Mutex<Observed>>);

impl Host for ScriptHost {
    fn print(&mut self, text: &str) {
        self.0.lock().unwrap().output.push(text.into());
    }
    fn present(&mut self, screen: &Grob, terminal: Option<&[String]>) {
        self.0.lock().unwrap().screen = Some(match terminal {
            Some(lines) => ppl_graphics::text::render_terminal(lines),
            None => screen.clone(),
        });
    }
    fn poll_key(&mut self) -> Result<Option<i64>, RuntimeError> {
        let mut seen = self.0.lock().unwrap();
        seen.clock_ms += 1.0;
        seen.advance(false);
        let Some(&Input::Key(code)) = seen.input.front() else {
            return Ok(None);
        };
        seen.input.pop_front();
        Ok(Some(code))
    }
    fn is_key_down(&mut self, _key: i64) -> Result<bool, RuntimeError> {
        Ok(false)
    }
    fn wait_key(&mut self, _timeout_s: Option<f64>) -> Result<Option<i64>, RuntimeError> {
        let mut seen = self.0.lock().unwrap();
        seen.advance(true);
        match seen.input.pop_front() {
            Some(Input::Key(code)) => Ok(Some(code)),
            Some(touch) => {
                seen.input.push_front(touch);
                Ok(None)
            }
            None => Err(RuntimeError::kind(ErrorKind::ScriptExhausted)),
        }
    }
    fn sleep(&mut self, seconds: f64) -> Result<(), RuntimeError> {
        self.0.lock().unwrap().clock_ms += seconds.max(0.0) * 1000.0;
        Ok(())
    }
    fn mouse_state(&mut self) -> Result<MouseState, RuntimeError> {
        let touch = self.0.lock().unwrap().take_touch();
        let contact = touch.map(|Touch { x, y }| MouseContact {
            x: x as i16,
            y: y as i16,
            origin_x: x as i16,
            origin_y: y as i16,
            kind: MouseKind::New,
        });
        Ok(MouseState {
            pointers: [contact, None],
        })
    }
    fn touch(&mut self) -> Result<Option<Touch>, RuntimeError> {
        Ok(self.0.lock().unwrap().take_touch())
    }
    fn dialog(&mut self, _: &Dialog, _: &Grob) -> Result<DialogResult, RuntimeError> {
        Err(RuntimeError::kind(ErrorKind::ScriptExhausted))
    }
    fn now_ms(&mut self) -> f64 {
        self.0.lock().unwrap().clock_ms
    }
    fn local_time(&mut self) -> (i64, i64, i64, i64, i64, f64) {
        (2026, 1, 1, 12, 0, 0.0)
    }
}

/// A value written as `FirmwareValue::display` writes the firmware's.
fn display(value: &serde_json::Value, top: bool) -> String {
    let text = |key: &str| value[key].as_str().unwrap_or_default().to_string();
    let items = |from: usize, to: usize| {
        value["value"].as_array().unwrap()[from..to]
            .iter()
            .map(|item| display(item, false))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let count = |key: &str| value[key].as_u64().unwrap() as usize;
    match value["type"].as_str().unwrap() {
        "real" => text("value"),
        "integer" => text("literal"),
        "complex" => format!("({},{})", text("real"), text("imaginary")),
        "string" if top => text("value"),
        "string" => value["value"].to_string(),
        "list" => format!("{{{}}}", items(0, value["value"].as_array().unwrap().len())),
        "matrix" if value["vector"] == true => format!("[{}]", items(0, count("columns"))),
        "matrix" => {
            let columns = count("columns");
            let rows: Vec<String> = (0..count("rows"))
                .map(|row| format!("[{}]", items(row * columns, (row + 1) * columns)))
                .collect();
            format!("[{}]", rows.join(", "))
        }
        "rational" => {
            let sign = if value["negative"] == true { "-" } else { "" };
            format!("{sign}{}/{}", text("numerator"), text("denominator"))
        }
        _ => value.to_string(),
    }
}

/// The first differing pixel count of a capture, outside the case's mask.
fn compare_capture(root: &Path, checkpoint: &Checkpoint, actual: &Grob) -> Result<(), String> {
    let load = |path: &Path| {
        let path = root.join(path);
        std::fs::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| Grob::read_png(&bytes))
            .map_err(|e| format!("{}: {e}", path.display()))
    };
    let reference = load(&checkpoint.reference)?;
    let mask = checkpoint.mask.as_deref().map(load).transpose()?;
    let ignored = |i: usize| {
        mask.as_ref()
            .is_some_and(|mask| mask.pixels()[i] & 0x00ff_ffff != 0)
    };
    if actual.pixels().len() != reference.pixels().len() {
        return Err(format!("checkpoint {}: size differs", checkpoint.label));
    }
    let changed = actual
        .pixels()
        .iter()
        .zip(reference.pixels())
        .enumerate()
        .filter(|(i, (a, r))| !ignored(*i) && (*a ^ *r) & 0x00ff_ffff != 0)
        .count();
    if changed == 0 {
        Ok(())
    } else {
        Err(format!(
            "checkpoint {}: {changed} pixels differ",
            checkpoint.label
        ))
    }
}

/// What differs from the case's expectations; empty when it passes.
fn run(root: &Path, case_file: &Path, case: &Case, fonts: bool) -> Vec<String> {
    let program = case_file.parent().unwrap().join(&case.program);
    let source = ppl_engine::source::Source::file(&program).unwrap();
    let file = ppl_syntax::SourceFile::new(&case.id, &source.text);
    let (compiled, diagnostics) = ppl_compiler::compile_source(&file, &Default::default());
    let Some(compiled) = compiled.map(Rc::new) else {
        let at = diagnostics.errors().next().map(|d| {
            let at = file.line_col(d.span.start);
            [at.line, at.col]
        });
        if case.expect.outcome == "compile_error"
            && case.expect.compile_error_at.is_none_or(|e| Some(e) == at)
        {
            return vec![];
        }
        return vec![format!("rejected at {at:?}")];
    };
    if case.expect.outcome == "compile_error" {
        return vec!["accepted, but the firmware rejects it".into()];
    }
    // The firmware suite runs with the calculator's own numbers.
    let mut session = SessionContext::new(
        ppl_vm::Settings {
            numeric_version: ppl_math::NumericVersion::Legacy15157,
            ..Default::default()
        },
        1,
    );
    let mut differences = Vec::new();
    for invocation in 0..case.repeat.unwrap_or(1) {
        let observed = Arc::new(Mutex::new(Observed {
            input: case.runtime_keys.as_deref().map(script).unwrap_or_default(),
            ..Default::default()
        }));
        let args = ppl_engine::arguments::json_args(
            case.args.as_deref().unwrap_or("[]"),
            &session.settings,
        )
        .unwrap();
        let mut screen = None;
        let result = session
            .run(
                SourceIdentity::new(&case.id, "1"),
                compiled.clone(),
                Box::new(ScriptHost(observed.clone())),
                Limits {
                    max_steps: Some(50_000_000),
                    ..Default::default()
                },
                false,
                |machine| {
                    let result = machine.call_function(&case.entry, args);
                    screen = Some(machine.screen().clone());
                    result
                },
            )
            .result;
        let observed = observed.lock().unwrap();
        match (&result, case.expect.outcome.as_str()) {
            (Ok(value), "completed") => {
                let expected = case
                    .expect
                    .return_sequence
                    .as_ref()
                    .map(|all| all[invocation].clone())
                    .or_else(|| case.expect.return_display.clone());
                let actual = display(&ppl_engine::arguments::encode(value), true);
                if expected.as_ref().is_some_and(|e| *e != actual) {
                    differences.push(format!("returned {actual:?}, expected {expected:?}"));
                }
            }
            (Err(error), "runtime_error") => {
                let actual = error.to_string();
                if case.expect.error_message.as_ref() != Some(&actual) {
                    differences.push(format!(
                        "error {actual:?}, expected {:?}",
                        case.expect.error_message
                    ));
                }
            }
            // The firmware suite stops an endless program after a time, this
            // test after a number of steps.
            (Err(error), "timed_out") if matches!(error.kind, ErrorKind::ResourceLimit(_)) => {}
            (Ok(_), expected) => differences.push(format!("completed, expected {expected}")),
            (Err(error), expected) => differences.push(format!("{error}, expected {expected}")),
        }
        if case
            .expect
            .output
            .as_ref()
            .is_some_and(|expected| *expected != observed.output)
        {
            differences.push(format!("printed {:?}", observed.output));
        }
        for checkpoint in &case.checkpoint {
            if checkpoint.nondeterministic.is_some() {
                continue;
            }
            if !root.join(&checkpoint.reference).exists() {
                ppl_diag::testing::skip(&format!(
                    "{} {}: no reference is stored",
                    case.id, checkpoint.label
                ));
                continue;
            }
            if !fonts {
                ppl_diag::testing::skip(&format!(
                    "{} {}: the screen needs the firmware's fonts",
                    case.id, checkpoint.label
                ));
                continue;
            }
            let actual = match checkpoint.label.as_str() {
                "return" => screen.as_ref(),
                label => observed.captures.get(label),
            };
            match actual {
                Some(actual) => differences.extend(compare_capture(root, checkpoint, actual).err()),
                None => differences.push(format!("checkpoint {} never came", checkpoint.label)),
            }
        }
    }
    differences
}

#[test]
fn every_stored_runtime_case_runs_on_native() {
    let known: KnownDifferences = toml::from_str(
        &std::fs::read_to_string(repository().join("tests/runtime/native-known-differences.toml"))
            .unwrap(),
    )
    .unwrap();
    let mut known: BTreeMap<(String, String), String> = known
        .difference
        .into_iter()
        .map(|d| ((d.suite, d.case), d.reason))
        .collect();
    let resource = std::env::var_os("PRIME_TEST_FACTORY_A")
        .map(|a| PathBuf::from(a).join("programs/misc/armfir.dat"));
    let fonts = resource.map(|path| {
        ppl_graphics::text::prime::PrimeFonts::load_resource(&path)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    });
    let helper = std::env::var_os("PPL_CAS_HELPER").is_some();
    let (mut ran, mut problems) = (0, Vec::new());
    for suite in ["runtime", "runtime-m14"] {
        let root = repository().join("tests").join(suite);
        let mut files: Vec<PathBuf> = std::fs::read_dir(root.join("cases"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|e| e == "toml"))
            .collect();
        files.sort();
        for path in files {
            let case: Case = toml::from_str(&std::fs::read_to_string(&path).unwrap())
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let listed = known.remove(&(suite.to_string(), case.id.clone()));
            if case.category == "cas" && !helper {
                ppl_diag::testing::skip(&format!("{suite}/{}: set PPL_CAS_HELPER", case.id));
                continue;
            }
            ran += 1;
            let test = || run(&root, &path, &case, fonts.is_some());
            let differences = match &fonts {
                Some(fonts) => {
                    ppl_graphics::text::prime::with_prime_fonts(fonts.clone(), test).unwrap()
                }
                None => test(),
            };
            let differences = differences.join("; ");
            match (&listed, differences.is_empty()) {
                (None, true) => {}
                (Some(reason), false) => {
                    println!("known    {suite}/{}: {differences} ({reason})", case.id)
                }
                (None, false) => problems.push(format!("{suite}/{}: {differences}", case.id)),
                // Without the fonts a screen difference cannot show.
                (Some(_), true) if fonts.is_none() && !case.checkpoint.is_empty() => {}
                (Some(_), true) => problems.push(format!(
                    "{suite}/{} passes now: remove it from native-known-differences.toml",
                    case.id
                )),
            }
        }
    }
    for (suite, case) in known.keys() {
        problems.push(format!("{suite}/{case} is listed but does not exist"));
    }
    println!("{ran} stored runtime cases ran on Native");
    assert!(ran >= 25, "{ran} cases");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
