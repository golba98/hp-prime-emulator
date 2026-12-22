//! Error traces keep every frame, and an attached debugger sees calls,
//! built-ins, returns and the uncaught error before any frame unwinds.
mod common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use common::Run;
use ppl_syntax::Span;
use ppl_vm::{
    DebugAction, Debugger, ErrorKind, HeadlessHost, Limits, Machine, ModuleSource, RuntimeError,
    SessionContext, SourceIdentity, Value, link_sources,
};

fn functions(e: &RuntimeError) -> Vec<String> {
    e.trace.iter().map(|f| f.function.clone()).collect()
}

#[test]
fn an_error_inside_expr_keeps_the_frames_that_ran_it() {
    let mut run = Run::new(
        "trace.hpprgm",
        r#"
        INNER() BEGIN LOCAL z:=0; RETURN EXPR("1/z"); END;
        EXPORT MAIN() BEGIN RETURN INNER(); END;
        "#,
    );
    let e = run.call("MAIN", &[]).unwrap_err();
    assert_eq!(e.kind, ErrorKind::DivisionByZero);
    let names = functions(&e);
    assert!(names.len() >= 3, "{names:?}");
    assert!(
        names.ends_with(&["INNER".into(), "MAIN".into()]),
        "{names:?}"
    );
    // The innermost frame is the expression's own code, with its text.
    let expression = e.trace[0].module.as_ref().expect("expression source");
    assert_eq!(expression.name, "<expr>");
    assert_eq!(expression.revision, "1/z");
}

#[test]
fn an_error_in_a_module_initialiser_keeps_the_calling_frames() {
    let sources: BTreeMap<String, ModuleSource> = [
        ("A", "EXPORT TOP() BEGIN RETURN SETUP(); END;"),
        (
            "B",
            "LOCAL broken:=1/0; EXPORT SETUP() BEGIN RETURN 1; END;",
        ),
    ]
    .into_iter()
    .map(|(name, source)| {
        (
            name.to_owned(),
            ModuleSource {
                identity: SourceIdentity::new(name, source),
                source: source.to_owned(),
            },
        )
    })
    .collect();
    let e = SessionContext::default()
        .run_linked(
            link_sources(&sources, "A").unwrap(),
            Box::new(HeadlessHost::new()),
            Limits::default(),
            false,
            |m| m.call_function("TOP", vec![]),
        )
        .result
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::DivisionByZero);
    let modules: Vec<_> = e
        .trace
        .iter()
        .map(|f| f.module.as_ref().map(|id| id.name.clone()))
        .collect();
    // B's initialiser first, then TOP in A that needed B.
    assert_eq!(modules.first(), Some(&Some("B".to_owned())), "{modules:?}");
    assert_eq!(modules.last(), Some(&Some("A".to_owned())), "{modules:?}");
    assert_eq!(e.trace.last().unwrap().function, "TOP");
}

#[test]
fn a_runtime_error_records_where_the_emulator_raised_it() {
    let mut run = Run::new(
        "origin.hpprgm",
        "EXPORT MAIN() BEGIN LOCAL l:={1,2}; RETURN l(5); END;",
    );
    let e = run.call("MAIN", &[]).unwrap_err();
    // The compiler records source paths with the platform's separator.
    let origin = e.rust_origin().expect("origin").replace('\\', "/");
    assert!(origin.starts_with("crates/ppl-vm/src/"), "{origin}");
    // The calculator's message is unchanged.
    assert!(!e.to_string().contains(".rs"), "{e}");
}

#[derive(Default)]
struct Recorded {
    events: Vec<String>,
    error_frames: Option<Vec<String>>,
}

struct Recorder(Rc<RefCell<Recorded>>);

impl Debugger for Recorder {
    fn on_statement(&mut self, _: &Machine, _: &str, _: Span, _: usize) -> DebugAction {
        DebugAction::Continue
    }
    fn on_call(&mut self, _: &Machine, function: &str, depth: usize) {
        self.0
            .borrow_mut()
            .events
            .push(format!("call {function} {depth}"));
    }
    fn on_return(&mut self, _: &Machine, function: &str, depth: usize, value: &Value) {
        let shown = value.display(ppl_vm::Settings::default().format());
        self.0
            .borrow_mut()
            .events
            .push(format!("return {function} {depth} {shown}"));
    }
    fn on_builtin(&mut self, _: &Machine, name: &str, args: &[Value]) {
        self.0
            .borrow_mut()
            .events
            .push(format!("builtin {name} {}", args.len()));
    }
    fn on_error(&mut self, machine: &Machine, error: &RuntimeError) {
        let frames = machine
            .call_stack()
            .into_iter()
            .map(|(function, _)| function)
            .collect();
        let mut recorded = self.0.borrow_mut();
        recorded.events.push(format!("error {:?}", error.kind));
        recorded.error_frames = Some(frames);
    }
}

fn recorded(source: &str) -> (Result<Value, RuntimeError>, Recorded) {
    let mut run = Run::new("hooks.hpprgm", source);
    let log = Rc::new(RefCell::new(Recorded::default()));
    run.machine
        .set_debugger(Some(Box::new(Recorder(log.clone()))));
    let result = run.call("MAIN", &[]);
    run.machine.set_debugger(None);
    let log = Rc::try_unwrap(log)
        .ok()
        .expect("debugger released")
        .into_inner();
    (result, log)
}

#[test]
fn a_debugger_sees_calls_builtins_and_returns_in_order() {
    let (result, log) = recorded(
        "SQUARE(x) BEGIN RETURN x*x; END;
         EXPORT MAIN() BEGIN RETURN ABS(SQUARE(3)); END;",
    );
    assert_eq!(result.unwrap().expect_i64("test").unwrap(), 9);
    assert_eq!(
        log.events,
        [
            // File-level variables are initialised first, as their own run.
            "call <file variables> 1",
            "return <file variables> 1 0",
            "call MAIN 1",
            "call SQUARE 2",
            "return SQUARE 2 9",
            "builtin ABS 1",
            "return MAIN 1 9",
        ],
    );
    assert!(log.error_frames.is_none());
}

#[test]
fn a_debugger_sees_an_uncaught_error_with_every_frame_still_active() {
    let (result, log) = recorded(
        "INNER() BEGIN LOCAL l:={1}; RETURN l(4); END;
         EXPORT MAIN() BEGIN RETURN INNER(); END;",
    );
    assert_eq!(result.unwrap_err().kind, ErrorKind::InvalidDimension);
    assert_eq!(
        log.error_frames.as_deref(),
        Some(&["INNER".to_owned(), "MAIN".to_owned()][..])
    );
    assert_eq!(log.events.last().unwrap(), "error InvalidDimension");
}

#[test]
fn an_error_that_iferr_catches_is_not_reported_to_the_debugger() {
    let (result, log) = recorded("EXPORT MAIN() BEGIN IFERR RETURN 1/0; THEN RETURN 7; END; END;");
    assert_eq!(result.unwrap().expect_i64("test").unwrap(), 7);
    assert!(log.error_frames.is_none(), "{:?}", log.events);
}
