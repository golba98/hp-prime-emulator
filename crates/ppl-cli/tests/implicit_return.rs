//! What a function returns when it ends without RETURN: the value of its last
//! statement. Every expected value was read from the G1 firmware 2.4.2
//! (2026-09-09); `the_firmware_agrees` asks it again when it is configured.
use serde_json::{Value, json};
use std::process::Command;

const HELLO: &str = "../../examples/HELLO.ppl";

fn real(n: &str) -> Value {
    json!({"type": "real", "value": n})
}

fn string(s: &str) -> Value {
    json!({"type": "string", "value": s})
}

fn list(items: &[&str]) -> Value {
    json!({"type": "list", "value": items.iter().map(|n| real(n)).collect::<Vec<_>>()})
}

/// A function body and what the firmware returns for it.
fn cases() -> Vec<(&'static str, Value)> {
    vec![
        // PRINT returns what it printed, with its type; PRINT() returns 1.
        (r#"PRINT("abc");"#, string("abc")),
        ("PRINT(5);", real("5")),
        ("PRINT({1,2});", list(&["1", "2"])),
        ("7; PRINT();", real("1")),
        // An expression.
        (r#""abc";"#, string("abc")),
        ("42;", real("42")),
        ("3==3;", real("1")),
        ("5; INNER();", real("77")),
        ("5; NOTHING();", real("0")),
        (r#"DEEP(3);"#, string("deep")),
        // An assignment returns the assigned value,
        ("LOCAL x; x:=6;", real("6")),
        (r#"LOCAL x; x:="hey";"#, string("hey")),
        ("LOCAL x; 8▶x;", real("8")),
        ("gg:=9;", real("9")),
        ("A:=11;", real("11")),
        ("12▶A;", real("12")),
        // and an element assignment the whole list or matrix.
        ("LOCAL l:={1,2,3}; l(2):=13;", list(&["1", "13", "3"])),
        ("LOCAL l:={1,2,3}; l[2]:=13;", list(&["1", "13", "3"])),
        ("LOCAL l:={1,2,3}; 13▶l(2);", list(&["1", "13", "3"])),
        ("LOCAL l:={1,2}; l(0):=9;", list(&["1", "2", "9"])),
        ("L1:={1,2,3}; L1(2):=13;", list(&["1", "13", "3"])),
        (
            "LOCAL m:=[[1,2],[3,4]]; m(1,2):=7;",
            json!({"type": "matrix", "vector": false, "rows": 2, "columns": 2,
                   "value": [real("1"), real("7"), real("3"), real("4")]}),
        ),
        (
            "LOCAL l:={1,2},x; x:=(l(1):=8); RETURN x;",
            list(&["8", "2"]),
        ),
        // Nothing, a declaration and a bare RETURN are 0.
        ("", real("0")),
        ("5; LOCAL x;", real("0")),
        ("5; LOCAL x:=3;", real("0")),
        ("5; RETURN;", real("0")),
        // A branch returns its last value; a branch not taken returns 0.
        ("5; IF 1 THEN 21; END;", real("21")),
        ("5; IF 0 THEN 21; END;", real("0")),
        ("5; IF 0 THEN 21; ELSE 22; END;", real("22")),
        ("5; IF 1 THEN 6; IF 0 THEN 7; END; END;", real("0")),
        (r#"IF 0 THEN RETURN 3; END; "tail";"#, string("tail")),
        ("5; CASE IF 1 THEN 31; END; DEFAULT 32; END;", real("31")),
        ("5; CASE IF 0 THEN 31; END; DEFAULT 32; END;", real("32")),
        ("5; CASE IF 0 THEN 31; END; END;", real("0")),
        ("5; IFERR 1/0; THEN 41; END;", real("41")),
        ("5; IFERR 43; THEN 41; END;", real("0")),
        ("5; IFERR 43; THEN 41; ELSE 44; END;", real("44")),
        // FOR returns the value of its last pass, 0 when BREAK or CONTINUE
        // cut that pass short.
        ("LOCAL i; FOR i FROM 1 TO 3 DO i*10; END;", real("30")),
        ("LOCAL i; FOR i FROM 3 DOWNTO 1 DO i*10; END;", real("10")),
        ("LOCAL i; 5; FOR i FROM 1 TO 0 DO i*10; END;", real("0")),
        (
            "LOCAL i; FOR i FROM 1 TO 3 DO IF i<3 THEN i*10; END; END;",
            real("0"),
        ),
        (
            "LOCAL i; FOR i FROM 1 TO 5 DO IF i==3 THEN BREAK; END; i*10; END;",
            real("0"),
        ),
        (
            "LOCAL i; FOR i FROM 1 TO 3 DO IF i==3 THEN CONTINUE; END; i*10; END;",
            real("0"),
        ),
        (
            "LOCAL i; FOR i FROM 1 TO 3 DO CASE IF i==3 THEN BREAK; END; DEFAULT i*10; END; END;",
            real("0"),
        ),
        (
            "LOCAL i,j; FOR i FROM 1 TO 2 DO FOR j FROM 1 TO 2 DO i*10+j; END; END;",
            real("22"),
        ),
        (
            "LOCAL i,j; FOR i FROM 1 TO 2 DO FOR j FROM 1 TO 2-i DO i*10+j; END; END;",
            real("0"),
        ),
        (
            "LOCAL i,l:={0,0,0}; FOR i FROM 1 TO 3 DO l(i):=i; END;",
            list(&["1", "2", "3"]),
        ),
        // REPEAT returns its condition; WHILE returns 0.
        ("REPEAT 5; UNTIL 7;", real("7")),
        ("REPEAT 5; BREAK; UNTIL 7;", real("0")),
        ("LOCAL i:=0; 5; WHILE i<2 DO i:=i+1; 50; END;", real("0")),
        ("WHILE 1 DO 5; BREAK; END;", real("0")),
    ]
}

/// One program that calls every case and returns the results as a list, so
/// the firmware has to boot once.
fn program() -> String {
    let mut source = String::from(
        "LOCAL gg:=0;\n\
         INNER() BEGIN 77; END;\n\
         NOTHING() BEGIN END;\n\
         DEEP(n) BEGIN IF n>0 THEN DEEP(n-1); ELSE \"deep\"; END; END;\n",
    );
    let mut calls = Vec::new();
    for (i, (body, _)) in cases().iter().enumerate() {
        source += &format!("RVAL{i}() BEGIN {body} END;\n");
        calls.push(format!("RVAL{i}()"));
    }
    source
        + &format!(
            "EXPORT RVALS() BEGIN RETURN {{{}}}; END;\n",
            calls.join(",")
        )
}

fn report(command: &mut Command) -> Value {
    let output = command.output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "{stderr}\n{}",
        String::from_utf8_lossy(&output.stdout)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn native(args: &[&str]) -> Value {
    report(
        Command::new(env!("CARGO_BIN_EXE_ppl"))
            .env("PPL_CONFIG", "/nonexistent/ppl-test-config.toml")
            .args(["run", "--engine", "native", "--json"])
            .args(args),
    )
}

/// Lists every case that differs, not only the first.
fn assert_cases(engine: &str, returned: &Value) {
    let returned = returned["value"].as_array().unwrap();
    assert_eq!(returned.len(), cases().len());
    let wrong: Vec<String> = cases()
        .iter()
        .zip(returned)
        .filter(|((_, expected), actual)| expected != *actual)
        .map(|((body, expected), actual)| {
            format!("{body}\n  expected {expected}\n  {engine} {actual}")
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "{} differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn hello_returns_the_string_it_printed() {
    let report = native(&[HELLO]);
    assert_eq!(report["return_value"], string("Hello from HP Prime!"));
    assert_eq!(report["output"].as_array().unwrap().len(), 1);
}

#[test]
fn a_function_without_return_returns_its_last_statement() {
    assert_cases(
        "native",
        &native(&["--entry", "RVALS", "-c", &program()])["return_value"],
    );
}

/// The result keeps no second reference that would copy the list on every
/// pass: 20 000 element stores in a last FOR stay fast.
#[test]
fn a_last_loop_that_fills_a_list_does_not_copy_it_each_pass() {
    let started = std::time::Instant::now();
    let report = native(&[
        "-c",
        "EXPORT FILL() BEGIN LOCAL i,l:=MAKELIST(0,X,1,10000); FOR i FROM 1 TO 10000 DO l(i):=i; END; END;",
    ]);
    assert_eq!(
        report["return_value"]["value"].as_array().unwrap().len(),
        10000
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
}

#[cfg(unix)]
#[test]
fn the_firmware_agrees() {
    use std::path::PathBuf;
    let Some(firmware) = std::env::var_os("PRIME_TEST_FIRMWARE").filter(|v| !v.is_empty()) else {
        ppl_diag::testing::skip("PRIME_TEST_FIRMWARE unset");
        return;
    };
    let factory = std::env::var_os("PRIME_TEST_FACTORY_A").expect("needs PRIME_TEST_FACTORY_A");
    let runner = std::env::var_os("PRIME_TEST_RUNNER").map_or_else(
        || PathBuf::from(env!("CARGO_BIN_EXE_ppl")).with_file_name("prime-emulator"),
        PathBuf::from,
    );
    let ask = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ppl"));
        command
            .env("PPL_CONFIG", "/nonexistent/ppl-test-config.toml")
            .args(["run", "--engine", "firmware", "--json", "--firmware"])
            .arg(&firmware)
            .arg("--factory-a")
            .arg(&factory)
            .arg("--firmware-runner")
            .arg(&runner);
        for (flag, variable) in [
            ("--os-rom", "PRIME_TEST_OS_ROM"),
            ("--init-data", "PRIME_TEST_INIT_DATA"),
        ] {
            if let Some(path) = std::env::var_os(variable).filter(|v| !v.is_empty()) {
                command.arg(flag).arg(path);
            }
        }
        report(command.args(args))["return_value"].clone()
    };
    std::thread::scope(|scope| {
        let hello = scope.spawn(|| ask(&[HELLO]));
        let all = ask(&["--entry", "RVALS", "-c", &program()]);
        assert_eq!(hello.join().unwrap(), string("Hello from HP Prime!"));
        assert_cases("firmware", &all);
    });
}
