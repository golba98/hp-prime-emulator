//! `--dump` and `--trace`: the Native front end's stages and the VM's
//! events, on the plain and the explicit-engine paths.
use std::process::Command;

const PPL: &str = env!("CARGO_BIN_EXE_ppl");

/// The CLI with the default engine pinned to native, independent of any
/// firmware configured on the developer's machine.
fn native_ppl() -> Command {
    let mut c = Command::new(PPL);
    c.env("PPL_ENGINE", "native")
        .env("PPL_CONFIG", "/nonexistent/ppl-test-config.toml")
        .env("NO_COLOR", "1");
    for asset in [
        "PPL_FIRMWARE",
        "PPL_OS_ROM",
        "PPL_FACTORY_A",
        "PPL_FIRMWARE_RUNNER",
        "PPL_FIRMWARE_INIT_DATA",
        "PPL_LOG",
        "RUST_LOG",
    ] {
        c.env_remove(asset);
    }
    c
}

fn invoke(args: &[&str]) -> (i32, String, String) {
    let o = native_ppl().args(args).output().unwrap();
    (
        o.status.code().unwrap(),
        String::from_utf8(o.stdout).unwrap(),
        String::from_utf8(o.stderr).unwrap(),
    )
}

/// Line numbers matter to the assertions below.
const PROGRAM: &str = "\
SQUARE(x)
BEGIN
  RETURN x*x;
END;
EXPORT MAIN()
BEGIN
  LOCAL a:=3;
  RETURN ABS(SQUARE(a));
END;
";

#[test]
fn check_dumps_each_front_end_stage_in_order_with_source_positions() {
    let (code, out, err) = invoke(&[
        "check",
        "-c",
        PROGRAM,
        "--dump",
        "bytecode,tokens",
        "--dump=ast",
    ]);
    assert_eq!(code, 0, "{err}");
    let at = |header: &str| {
        out.find(header)
            .unwrap_or_else(|| panic!("{header} in:\n{out}"))
    };
    assert!(at("== tokens ==") < at("== ast ==") && at("== ast ==") < at("== bytecode =="));
    assert!(out.contains("      1:1  Ident(\"SQUARE\")"), "{out}");
    assert!(out.contains("Program {"), "{out}");
    assert!(out.contains("constants (1):\n  k0     number 3\n"), "{out}");
    assert!(
        out.contains("fn MAIN (params 0, locals 1, exported) at 5:1:"),
        "{out}"
    );
    assert!(
        out.contains("Call { func: 0, argc: 1 }    ; SQUARE"),
        "{out}"
    );
}

#[test]
fn tokens_print_even_when_the_program_does_not_compile() {
    let (code, out, _) = invoke(&[
        "check",
        "-c",
        "EXPORT BROKEN() BEGIN RETURN 1 +; END;",
        "--dump",
        "tokens,bytecode",
    ]);
    assert_ne!(code, 0);
    assert!(out.contains("== tokens ==\n"), "{out}");
    assert!(!out.contains("== bytecode =="), "{out}");
}

#[test]
fn json_check_carries_the_dumps_and_keeps_the_old_disassembly() {
    let (code, out, err) = invoke(&[
        "check",
        "-c",
        PROGRAM,
        "--engine",
        "native",
        "--json",
        "--dump-bytecode",
        "--dump",
        "tokens",
    ]);
    assert_eq!(code, 0, "{err}");
    let report: serde_json::Value = serde_json::from_str(&out).unwrap();
    let backend = &report["backend"];
    assert!(
        backend["disassembly"]
            .as_str()
            .unwrap()
            .contains("fn MAIN (params 0, locals 1):"),
        "{backend}"
    );
    assert!(
        backend["dumps"]["bytecode"]
            .as_str()
            .unwrap()
            .contains("constants (1):")
    );
    assert!(
        backend["dumps"]["tokens"]
            .as_str()
            .unwrap()
            .contains("Ident(\"MAIN\")")
    );
    assert!(report["tool"]["git_sha"].is_string(), "{report}");
}

#[test]
fn trace_records_statements_calls_builtins_and_returns() {
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("trace.txt");
    let (code, _, err) = invoke(&[
        "run",
        "-c",
        PROGRAM,
        "--trace",
        "--trace-file",
        trace.to_str().unwrap(),
        "-q",
    ]);
    assert_eq!(code, 0, "{err}");
    let text = std::fs::read_to_string(&trace).unwrap();
    for needle in [
        "  1  MAIN 7:3  statement",
        "  1  MAIN 8:3  statement",
        "  2    SQUARE 3:3  call",
        "  2    SQUARE 3:3  return 9",
        "  1  MAIN 8:10  builtin ABS(9)",
        "  1  MAIN 8:3  return 9",
    ] {
        assert!(text.contains(needle), "{needle:?} in:\n{text}");
    }
    // The explicit Native engine traces the same way.
    let (code, _, err) = invoke(&[
        "run",
        "-c",
        PROGRAM,
        "--engine",
        "native",
        "--json",
        "--trace=calls",
    ]);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("SQUARE 3:3  return 9"), "{err}");
    assert!(!err.contains("statement"), "{err}");
}

#[test]
fn a_selective_trace_still_records_the_uncaught_error_and_its_origin() {
    let (code, _, err) = invoke(&[
        "run",
        "-c",
        "EXPORT BAD() BEGIN LOCAL l:={1}; RETURN l(3); END;",
        "--trace=builtins",
    ]);
    assert_eq!(code, 3, "{err}");
    assert!(
        err.contains("BAD 1:41  error Error: Invalid dimension"),
        "{err}"
    );
    // The compiler records source paths with the platform's separator.
    let err = err.replace('\\', "/");
    assert!(err.contains("(raised at crates/ppl-vm/src/"), "{err}");
}

#[test]
fn dumps_and_traces_are_refused_for_the_firmware_engine() {
    for option in ["--dump=ast", "--trace"] {
        let (code, _, err) = invoke(&["run", "-c", PROGRAM, "--engine", "firmware", option]);
        assert_ne!(code, 0, "{option}");
        assert!(err.contains("use --engine native"), "{option}: {err}");
    }
}
