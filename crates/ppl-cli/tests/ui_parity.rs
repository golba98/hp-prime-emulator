//! The stored UI parity cases, run on Native PPL and the G1 firmware.
//!
//! This needs HP's firmware, which the repository does not contain. It runs
//! when `PRIME_TEST_UI_PARITY=1` is set on a machine where the firmware is
//! configured (`ppl doctor --engine firmware`), and is skipped otherwise.
//! The harness's own logic is tested without firmware in `cmd/parity.rs`.
use std::process::Command;

#[test]
fn stored_cases_are_as_expected_on_both_engines() {
    if std::env::var_os("PRIME_TEST_UI_PARITY").is_none() {
        ppl_diag::testing::skip("set PRIME_TEST_UI_PARITY=1 with the G1 firmware configured");
        return;
    }
    let out = std::env::temp_dir().join(format!("ppl-ui-parity-{}", std::process::id()));
    let cases = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/parity");
    let output = Command::new(env!("CARGO_BIN_EXE_ppl"))
        .args(["parity", "run", cases, "--jobs", "4", "--out"])
        .arg(&out)
        .output()
        .expect("ppl runs");
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{report}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = std::fs::remove_dir_all(&out);
}
