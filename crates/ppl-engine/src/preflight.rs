//! Read-only setup checks. These checks never boot firmware or open USB.
//!
//! Besides the firmware files, [`inspect`] asks the helper which session
//! protocol and commit it was built from (`prime-emulator protocol`, which
//! loads no firmware), and, in a source checkout, warns when `ppl` or the
//! helper is older than the sources it is built from.
use crate::{Engine, firmware_options::AssetPaths};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Passed,
    Failed,
    NotChecked,
    /// Usable, but likely to cause confusing results (a stale binary).
    Warning,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupCheck {
    pub component: String,
    pub status: CheckStatus,
    pub path: Option<PathBuf>,
    pub message: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreflightReport {
    pub schema_version: u32,
    pub engine: Engine,
    pub checks: Vec<SetupCheck>,
    pub resolved_paths: Option<AssetPaths>,
    /// The checking binary's build (`ppl_diag::BuildInfo`), when registered.
    #[serde(default)]
    pub build: Value,
}
impl PreflightReport {
    pub fn passed(&self) -> bool {
        !self
            .checks
            .iter()
            .any(|check| check.status == CheckStatus::Failed)
    }
    pub fn warnings(&self) -> usize {
        self.checks
            .iter()
            .filter(|check| check.status == CheckStatus::Warning)
            .count()
    }
    pub fn summary(&self) -> String {
        let warnings = match self.warnings() {
            0 => String::new(),
            n => format!(" ({n} warning(s))"),
        };
        if self.engine == Engine::Native {
            format!("Native PPL is available; firmware resources are not required{warnings}")
        } else if self.passed() {
            format!(
                "Firmware files and helper are available; startup still checks firmware capabilities{warnings}"
            )
        } else {
            format!(
                "Firmware setup needs attention: {} failed check(s)",
                self.checks
                    .iter()
                    .filter(|check| check.status == CheckStatus::Failed)
                    .count()
            )
        }
    }
    fn add(&mut self, component: &str, path: Option<PathBuf>, result: Result<String, String>) {
        let (status, message) = match result {
            Ok(message) => (CheckStatus::Passed, message),
            Err(message) => (CheckStatus::Failed, message),
        };
        self.checks.push(SetupCheck {
            component: component.into(),
            status,
            path,
            message,
        });
    }
    fn unchecked(&mut self, component: &str, path: Option<PathBuf>, message: &str) {
        self.checks.push(SetupCheck {
            component: component.into(),
            status: CheckStatus::NotChecked,
            path,
            message: message.into(),
        });
    }
    fn set(
        &mut self,
        component: &str,
        status: CheckStatus,
        path: Option<PathBuf>,
        message: String,
    ) {
        let check = SetupCheck {
            component: component.into(),
            status,
            path,
            message,
        };
        match self.checks.iter_mut().find(|c| c.component == component) {
            Some(existing) => *existing = check,
            None => self.checks.push(check),
        }
    }
}

/// Resolve the same flag/environment/config precedence used by execution.
/// Native checking deliberately does not read optional firmware configuration.
/// Reads files only; the GUI uses this to choose its engine.
pub fn inspect(engine: Engine, overrides: AssetPaths) -> PreflightReport {
    let resolved = if engine == Engine::Native {
        Ok(overrides)
    } else {
        overrides.resolve()
    };
    let mut report = inspect_resolved(engine, resolved, cfg!(unix));
    report.build = crate::tool_identity();
    report
}

/// [`inspect`], plus what `ppl doctor` adds: this binary's build, whether it
/// or the helper is older than its sources (source checkouts), and the
/// helper's own protocol and commit (`prime-emulator protocol`, which loads
/// no firmware).
pub fn inspect_with_helper(engine: Engine, overrides: AssetPaths) -> PreflightReport {
    let mut report = inspect(engine, overrides);
    let ours = ppl_diag::build::current();
    check_own_build(&mut report, ours);
    let helper = report
        .checks
        .iter()
        .find(|c| c.component == "helper" && c.status == CheckStatus::Passed)
        .and_then(|c| c.path.clone());
    if let Some(helper) = helper {
        let identity = query_helper(&helper, Duration::from_secs(10));
        check_helper(&mut report, &helper, identity, ours);
    }
    report
}

/// `PASS`, `FAIL`, `WARN` or `NOT CHECKED`.
pub fn status_label(status: CheckStatus) -> &'static str {
    match status {
        CheckStatus::Passed => "PASS",
        CheckStatus::Failed => "FAIL",
        CheckStatus::NotChecked => "NOT CHECKED",
        CheckStatus::Warning => "WARN",
    }
}

/// A Markdown block for a bug report: the build, platform, diagnostics
/// locations, `extra` lines (the IDE adds its engine state), and every
/// check. Home is shown as `~`.
pub fn bug_report_markdown(report: &PreflightReport, extra: &[(String, String)]) -> String {
    use std::fmt::Write as _;
    let tilde = ppl_diag::paths::tilde_text;
    let mut out = String::new();
    let _ = writeln!(out, "### Environment\n");
    let _ = writeln!(out, "- ppl: {}", ppl_diag::build::describe_current());
    let _ = writeln!(
        out,
        "- platform: {} {}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let _ = writeln!(out, "- engine checked: {:?}", report.engine);
    for (name, value) in ppl_diag::report::diagnostics_lines().iter().chain(extra) {
        let _ = writeln!(out, "- {name}: {}", tilde(value));
    }
    let _ = writeln!(out, "\n### Setup checks\n");
    let _ = writeln!(out, "{}\n", report.summary());
    for check in &report.checks {
        let _ = write!(
            out,
            "- {} `{}`: {}",
            status_label(check.status),
            check.component,
            tilde(&check.message)
        );
        if let Some(path) = &check.path {
            let _ = write!(out, " (`{}`)", ppl_diag::paths::tilde(path));
        }
        let _ = writeln!(out);
    }
    out
}

/// What `prime-emulator protocol` prints.
#[derive(Debug, Clone, Deserialize)]
pub struct HelperIdentity {
    pub protocol: u32,
    pub inspection_schema: u32,
    #[serde(default)]
    pub build: Value,
}

/// Runs `<runner> protocol` (no firmware is loaded).
pub fn query_helper(runner: &Path, timeout: Duration) -> Result<HelperIdentity, String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let mut child = Command::new(runner)
        .arg("protocol")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start the helper: {e}"))?;
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if started.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "the helper did not answer `protocol` within {} s",
                timeout.as_secs()
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let mut stdout = String::new();
    let mut stderr = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_string(&mut stdout);
    }
    if let Some(mut err) = child.stderr.take() {
        let _ = err.read_to_string(&mut stderr);
    }
    if !status.success() {
        let first = stderr.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
        return Err(format!(
            "`prime-emulator protocol` failed ({status}): {first}. A helper without this command was built before this ppl"
        ));
    }
    serde_json::from_str(stdout.trim())
        .map_err(|e| format!("unexpected `prime-emulator protocol` output ({e})"))
}

fn rebuild_hint(profile: Option<&str>) -> String {
    match profile {
        Some("release") => "cargo build --release -p prime-emulator".into(),
        Some("debug") | None => "cargo build -p prime-emulator".into(),
        Some(other) => format!("cargo build --profile {other} -p prime-emulator"),
    }
}

/// Protocol and commit agreement between `ppl` and its helper, and whether
/// the helper binary is older than its sources.
pub fn check_helper(
    report: &mut PreflightReport,
    helper: &Path,
    identity: Result<HelperIdentity, String>,
    ours: Option<&ppl_diag::BuildInfo>,
) {
    let hint = rebuild_hint(ours.map(|b| b.profile));
    match &identity {
        Ok(found) if found.protocol == crate::session::VERSION => report.set(
            "session_compatibility",
            CheckStatus::Passed,
            None,
            format!(
                "Helper speaks session protocol {}, as this ppl expects; firmware capabilities are negotiated at startup",
                found.protocol
            ),
        ),
        Ok(found) => report.set(
            "session_compatibility",
            CheckStatus::Failed,
            Some(helper.to_path_buf()),
            format!(
                "Helper speaks session protocol {}, this ppl speaks {}; rebuild the helper: {hint}",
                found.protocol,
                crate::session::VERSION
            ),
        ),
        Err(error) => report.set(
            "session_compatibility",
            CheckStatus::Failed,
            Some(helper.to_path_buf()),
            format!("{error}; rebuild the helper: {hint}"),
        ),
    }
    let theirs = identity
        .as_ref()
        .ok()
        .and_then(|i| i.build.get("git_sha"))
        .and_then(Value::as_str)
        .filter(|sha| *sha != "unknown");
    match (ours.map(|b| b.git_sha).filter(|s| *s != "unknown"), theirs) {
        (Some(ours), Some(theirs)) if ours == theirs => report.set(
            "helper_build",
            CheckStatus::Passed,
            None,
            format!("Helper and ppl were built from commit {ours}"),
        ),
        (Some(ours), Some(theirs)) => report.set(
            "helper_build",
            CheckStatus::Failed,
            Some(helper.to_path_buf()),
            format!(
                "Helper was built from commit {theirs}, ppl from {ours}; rebuild the helper: {hint}"
            ),
        ),
        _ => report.set(
            "helper_build",
            CheckStatus::NotChecked,
            None,
            "Build commits are unknown for ppl or the helper".into(),
        ),
    }
    if let Some(root) = ours.and_then(ppl_diag::BuildInfo::source_root) {
        match stale_against_sources(helper, &root, HELPER_CRATES) {
            Some((source, _)) => report.set(
                "helper_freshness",
                CheckStatus::Warning,
                Some(helper.to_path_buf()),
                format!(
                    "Helper binary is older than its source {}; it may not contain your changes: {hint}",
                    source.strip_prefix(&root).unwrap_or(&source).display()
                ),
            ),
            None => report.set(
                "helper_freshness",
                CheckStatus::Passed,
                None,
                "Helper binary is newer than its sources".into(),
            ),
        }
    }
}

fn check_own_build(report: &mut PreflightReport, ours: Option<&ppl_diag::BuildInfo>) {
    let Some(ours) = ours else {
        return;
    };
    report.set(
        "build",
        CheckStatus::Passed,
        None,
        format!("ppl {}", ours.long_version()),
    );
    let Some(root) = ours.source_root() else {
        return;
    };
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let crates: Vec<String> = crate_names(&root)
        .into_iter()
        .filter(|name| !PPL_EXCLUDED.contains(&name.as_str()))
        .collect();
    if let Some((source, _)) = stale_against_sources(&exe, &root, &crates) {
        report.set(
            "ppl_freshness",
            CheckStatus::Warning,
            Some(exe),
            format!(
                "This ppl is older than its source {}; rebuild it to test your changes",
                source.strip_prefix(&root).unwrap_or(&source).display()
            ),
        );
    }
}

/// Crates compiled into the firmware helper.
pub const HELPER_CRATES: &[&str] = &[
    "prime-emulator",
    "ppl-engine",
    "ppl-syntax",
    "ppl-math",
    "ppl-compiler",
    "ppl-vm",
    "ppl-graphics",
    "ppl-cas",
    "ppl-diag",
];
/// Crates not compiled into `ppl`.
const PPL_EXCLUDED: &[&str] = &["prime-emulator", "ppl-bench"];

fn crate_names(root: &Path) -> Vec<String> {
    std::fs::read_dir(root.join("crates"))
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter(|e| e.path().join("Cargo.toml").is_file())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// The newest `src/**/*.rs`, `Cargo.toml` or `build.rs` of `crates`.
pub fn newest_source<S: AsRef<str>>(root: &Path, crates: &[S]) -> Option<(PathBuf, SystemTime)> {
    fn consider(path: PathBuf, best: &mut Option<(PathBuf, SystemTime)>) {
        if let Ok(modified) = path.metadata().and_then(|m| m.modified()) {
            if best.as_ref().is_none_or(|(_, t)| modified > *t) {
                *best = Some((path, modified));
            }
        }
    }
    fn walk(dir: &Path, best: &mut Option<(PathBuf, SystemTime)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => walk(&path, best),
                Ok(kind) if kind.is_file() && path.extension().is_some_and(|x| x == "rs") => {
                    consider(path, best)
                }
                _ => {}
            }
        }
    }
    let mut best = None;
    for name in crates {
        let dir = root.join("crates").join(name.as_ref());
        walk(&dir.join("src"), &mut best);
        consider(dir.join("Cargo.toml"), &mut best);
        consider(dir.join("build.rs"), &mut best);
    }
    best
}

/// The newest source when it is newer than `binary`.
pub fn stale_against_sources<S: AsRef<str>>(
    binary: &Path,
    root: &Path,
    crates: &[S],
) -> Option<(PathBuf, SystemTime)> {
    let built = binary.metadata().and_then(|m| m.modified()).ok()?;
    newest_source(root, crates).filter(|(_, modified)| *modified > built)
}
fn inspect_resolved(
    engine: Engine,
    paths: Result<AssetPaths, String>,
    unix: bool,
) -> PreflightReport {
    let mut report = PreflightReport {
        schema_version: 1,
        engine,
        checks: Vec::new(),
        resolved_paths: None,
        build: Value::Null,
    };
    if engine == Engine::Native {
        report.add(
            "native",
            None,
            Ok("Native PPL execution is available".into()),
        );
        return report;
    }
    report.add(
        "platform",
        None,
        if unix {
            Ok("Firmware process supervision is available on this platform".into())
        } else {
            Err(
                "Firmware mode currently requires Linux or macOS; Native PPL remains available"
                    .into(),
            )
        },
    );
    let paths = match paths {
        Ok(paths) => paths,
        Err(error) => {
            report.add("configuration", None, Err(error));
            return report;
        }
    };
    report.resolved_paths = Some(paths.clone());
    report.add("firmware", paths.firmware.clone(), match &paths.firmware {
        Some(path) => crate::firmware_options::validate_firmware_elf(path).map(|()| "Little-endian ARM ELF32 header is valid; executable loading is checked at startup".into()),
        None => Err("Select the G1 firmware ELF file (--firmware or PPL_FIRMWARE)".into()),
    });
    let resource = paths
        .factory_a
        .as_ref()
        .map(|path| path.join("programs/misc/armfir.dat"));
    report.add(
        "factory_resources",
        resource.clone(),
        match &resource {
            Some(path) if path.is_file() => Ok("Factory resource file is present".into()),
            Some(path) => Err(format!(
                "Factory resources are incomplete: missing {}",
                path.display()
            )),
            None => Err(
                "Select the extracted factory A directory (--factory-a or PPL_FACTORY_A)".into(),
            ),
        },
    );
    match &paths.os_rom {
        Some(path) => report.add(
            "os_rom",
            Some(path.clone()),
            if path.is_file() {
                Ok("OS ROM file is present".into())
            } else {
                Err(format!("OS ROM is missing: {}", path.display()))
            },
        ),
        None => report.unchecked("os_rom", None, "No optional OS ROM selected"),
    }
    match &paths.init_data {
        Some(path) => {
            for drive in ["A", "C"] {
                let directory = path.join(drive);
                report.add(&format!("initialized_{drive}"), Some(directory.clone()), if directory.is_dir() { Ok(format!("Initialized drive {drive} is present")) } else { Err(format!("Initialized storage is missing drive {drive}: {}", path.display())) });
            }
        }
        None => report.unchecked("initialized_storage", None, "No initialized storage selected; a new calculator profile may open the firmware's first-run setup"),
    }
    match crate::firmware::discover_runner(paths.runner.as_deref()) {
        Ok(path) => report.add(
            "helper",
            Some(path),
            Ok("Helper executable is present".into()),
        ),
        Err(error) => report.add("helper", paths.runner.clone(), Err(error)),
    }
    report.unchecked("session_compatibility", None, "Session protocol and firmware observation capabilities are negotiated at startup; this check does not boot firmware");
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reports_all_missing_resources_without_creating_any_files() {
        let root = tempfile::tempdir().unwrap();
        let paths = AssetPaths {
            firmware: Some(root.path().join("missing.elf")),
            factory_a: Some(root.path().join("factory")),
            os_rom: Some(root.path().join("missing.rom")),
            init_data: Some(root.path().join("initialized")),
            runner: Some(root.path().join("missing-helper")),
        };
        let report = inspect_resolved(Engine::Firmware, Ok(paths), true);
        for component in [
            "firmware",
            "factory_resources",
            "os_rom",
            "initialized_A",
            "initialized_C",
            "helper",
        ] {
            assert!(
                report.checks.iter().any(
                    |check| check.component == component && check.status == CheckStatus::Failed
                ),
                "{component}: {report:?}"
            );
        }
        assert!(!report.passed());
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
    }
    fn sample_build(sha: &'static str, manifest_dir: &'static str) -> ppl_diag::BuildInfo {
        ppl_diag::BuildInfo {
            package: "ppl-cli",
            version: "0.2.0",
            git_sha: sha,
            git_dirty: Some(false),
            profile: "release",
            target: "test",
            rustc: "1",
            manifest_dir,
        }
    }
    fn helper_report() -> PreflightReport {
        inspect_resolved(Engine::Firmware, Ok(AssetPaths::default()), true)
    }
    fn status(report: &PreflightReport, component: &str) -> Option<CheckStatus> {
        report
            .checks
            .iter()
            .find(|c| c.component == component)
            .map(|c| c.status)
    }
    #[test]
    fn a_helper_from_another_commit_or_protocol_fails_with_the_rebuild_command() {
        let ours = sample_build("aaaaaaa", "/nowhere/crates/ppl-cli");
        let identity = |protocol, sha: &str| {
            Ok(HelperIdentity {
                protocol,
                inspection_schema: 1,
                build: serde_json::json!({"git_sha": sha}),
            })
        };
        let helper = Path::new("/bin/prime-emulator");
        let mut same = helper_report();
        check_helper(
            &mut same,
            helper,
            identity(crate::session::VERSION, "aaaaaaa"),
            Some(&ours),
        );
        assert_eq!(
            status(&same, "session_compatibility"),
            Some(CheckStatus::Passed)
        );
        assert_eq!(status(&same, "helper_build"), Some(CheckStatus::Passed));
        let mut other = helper_report();
        check_helper(
            &mut other,
            helper,
            identity(crate::session::VERSION, "bbbbbbb"),
            Some(&ours),
        );
        assert_eq!(status(&other, "helper_build"), Some(CheckStatus::Failed));
        let message = &other
            .checks
            .iter()
            .find(|c| c.component == "helper_build")
            .unwrap()
            .message;
        assert!(
            message.contains("bbbbbbb")
                && message.contains("cargo build --release -p prime-emulator"),
            "{message}"
        );
        let mut old = helper_report();
        check_helper(
            &mut old,
            helper,
            Err("`prime-emulator protocol` failed".into()),
            Some(&ours),
        );
        assert_eq!(
            status(&old, "session_compatibility"),
            Some(CheckStatus::Failed)
        );
        assert_eq!(status(&old, "helper_build"), Some(CheckStatus::NotChecked));
        let mut wrong = helper_report();
        check_helper(
            &mut wrong,
            helper,
            identity(crate::session::VERSION + 1, "aaaaaaa"),
            Some(&ours),
        );
        assert_eq!(
            status(&wrong, "session_compatibility"),
            Some(CheckStatus::Failed)
        );
        assert!(!wrong.passed());
    }
    #[test]
    fn a_binary_older_than_its_sources_is_reported() {
        let root = tempfile::tempdir().unwrap();
        let crate_dir = root.path().join("crates/prime-emulator/src/deep");
        std::fs::create_dir_all(&crate_dir).unwrap();
        let binary = root.path().join("prime-emulator");
        std::fs::write(&binary, "old").unwrap();
        let old = SystemTime::now() - Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(&binary)
            .unwrap()
            .set_modified(old)
            .unwrap();
        std::fs::write(crate_dir.join("new.rs"), "// newer").unwrap();
        let (newest, _) = stale_against_sources(&binary, root.path(), &["prime-emulator"]).unwrap();
        assert!(
            newest.ends_with("crates/prime-emulator/src/deep/new.rs"),
            "{}",
            newest.display()
        );
        std::fs::File::options()
            .write(true)
            .open(&binary)
            .unwrap()
            .set_modified(SystemTime::now() + Duration::from_secs(3600))
            .unwrap();
        assert!(stale_against_sources(&binary, root.path(), &["prime-emulator"]).is_none());
    }
    #[test]
    fn native_is_independent_of_firmware_configuration_and_platform() {
        let report = inspect_resolved(Engine::Native, Err("bad optional config".into()), false);
        assert!(report.passed());
        assert!(report.summary().contains("Native PPL"));
        assert!(report.resolved_paths.is_none());
    }
    #[test]
    fn unsupported_platform_and_bad_configuration_are_actionable() {
        let report = inspect_resolved(
            Engine::Firmware,
            Err("config.toml: unknown field".into()),
            false,
        );
        assert_eq!(report.checks.len(), 2);
        assert!(
            report.checks[0]
                .message
                .contains("Native PPL remains available")
        );
        assert_eq!(report.checks[1].component, "configuration");
        assert!(!report.passed());
    }
    #[test]
    #[cfg(unix)]
    fn valid_files_do_not_claim_runtime_or_protocol_verification() {
        let root = tempfile::tempdir().unwrap();
        let firmware = root.path().join("firmware.elf");
        let mut header = [0u8; 52];
        header[..6].copy_from_slice(b"\x7fELF\x01\x01");
        header[18] = 40;
        std::fs::write(&firmware, header).unwrap();
        std::fs::create_dir_all(root.path().join("factory/programs/misc")).unwrap();
        std::fs::write(root.path().join("factory/programs/misc/armfir.dat"), []).unwrap();
        let paths = AssetPaths {
            firmware: Some(firmware),
            factory_a: Some(root.path().join("factory")),
            runner: Some(std::env::current_exe().unwrap()),
            ..Default::default()
        };
        let report = inspect_resolved(Engine::Firmware, Ok(paths), true);
        assert!(report.passed(), "{report:?}");
        assert!(
            report
                .checks
                .iter()
                .any(|check| check.component == "session_compatibility"
                    && check.status == CheckStatus::NotChecked)
        );
        assert!(report.summary().contains("startup still checks"));
        assert_eq!(report.warnings(), 0);
        let encoded = serde_json::to_vec(&report).unwrap();
        let decoded: PreflightReport = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded.checks, report.checks);
    }
}
