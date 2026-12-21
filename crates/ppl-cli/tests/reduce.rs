//! `ppl reduce`: shrinking a program to what still makes a test pass.
use std::process::Command;

const PPL: &str = env!("CARGO_BIN_EXE_ppl");

/// The CLI with the default engine pinned to native, independent of any
/// firmware configured on the developer's machine. The test commands that
/// `reduce` starts inherit this environment.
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

fn invoke(args: &[&str]) -> (i32, String) {
    let o = native_ppl().args(args).output().unwrap();
    (
        o.status.code().unwrap(),
        String::from_utf8(o.stderr).unwrap(),
    )
}

/// Forty lines, of which a handful lead to the runtime error.
#[cfg(unix)]
const FORTY_LINES: &str = "\
// The error is deep inside; most of this is unrelated.
EXPORT GCOUNT:=7;
LOCAL table:={1,2,3};
HELPER(n);
STEP2(x);

EXPORT SHRINK()
BEGIN
  LOCAL total:=0, i;
  FOR i FROM 1 TO 5 DO
    total:=total+HELPER(i);
  END;
  IF total>10 THEN
    total:=total-1;
  ELSE
    total:=total+1;
  END;
  PRINT(total);
  LOCAL s:=\"text\";
  s:=s+\"more\";
  RETURN STEP2(total);
END;

HELPER(n)
BEGIN
  LOCAL k:=n*2;
  k:=k+GCOUNT;
  RETURN k+table(1);
END;

STEP2(x)
BEGIN
  LOCAL list:={4,5,6};
  WHILE x>100 DO
    x:=x-50;
  END;
  list(2):=x;
  PRINT(list);
  RETURN list(9);
END;
";

#[cfg(unix)]
#[test]
fn a_runtime_error_is_reduced_to_the_statements_that_raise_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("SHRINK.ppl");
    std::fs::write(&file, FORTY_LINES).unwrap();
    assert_eq!(FORTY_LINES.lines().count(), 40);
    // Passes while `ppl run` still reports the same error.
    let script =
        r#"out=$("$0" run "$1" 2>&1); case "$out" in *"Invalid dimension"*) exit 0;; esac; exit 1"#;
    let (code, stderr) = invoke(&[
        "reduce",
        file.to_str().unwrap(),
        "--timeout-s",
        "30",
        "--test",
        "sh",
        "-c",
        script,
        PPL,
        "{}",
    ]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stderr.contains("reduced 40 lines"), "{stderr}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), FORTY_LINES);
    let reduced = std::fs::read_to_string(dir.path().join("SHRINK.reduced.ppl")).unwrap();
    assert!(reduced.contains("RETURN list(9);"), "{reduced}");
    assert!(reduced.lines().count() <= 12, "{reduced}");
    for gone in ["HELPER", "WHILE", "PRINT", "table", "//"] {
        assert!(!reduced.contains(gone), "{gone} survived:\n{reduced}");
    }
    let o = native_ppl()
        .args(["run", "--entry", "SHRINK"])
        .arg(dir.path().join("SHRINK.reduced.ppl"))
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&o.stderr).contains("Invalid dimension"));
}

#[test]
fn a_test_that_fails_on_the_input_is_refused_with_its_output() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("BROKEN.ppl");
    std::fs::write(&file, "EXPORT BROKEN()\nBEGIN\n  RETURN 1+;\nEND;\n").unwrap();
    let (code, stderr) = invoke(&["reduce", file.to_str().unwrap(), "--test", PPL, "check"]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("the test does not pass on"), "{stderr}");
    assert!(stderr.contains("its output ended with:"), "{stderr}");
    assert!(!dir.path().join("BROKEN.reduced.ppl").exists());
}

#[test]
fn the_result_never_replaces_the_input() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("SAME.ppl");
    std::fs::write(&file, "EXPORT SAME() BEGIN RETURN 1; END;\n").unwrap();
    let path = file.to_str().unwrap();
    let (code, stderr) = invoke(&["reduce", path, "--out", path, "--test", PPL, "check"]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("would overwrite the input"), "{stderr}");
}

#[cfg(unix)]
#[test]
fn a_test_slower_than_the_timeout_is_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("SLOW.ppl");
    std::fs::write(&file, "EXPORT SLOW() BEGIN RETURN 1; END;\n").unwrap();
    let started = std::time::Instant::now();
    let (code, stderr) = invoke(&[
        "reduce",
        file.to_str().unwrap(),
        "--timeout-s",
        "0.3",
        "--test",
        "sh",
        "-c",
        "sleep 30",
    ]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("timed out after 0.3 s"), "{stderr}");
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
}
