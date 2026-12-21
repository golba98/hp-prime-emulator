//! Optional real-firmware test of the live session protocol (M12).
//!
//! Requires the proprietary HP firmware, which is never bundled:
//! `PRIME_TEST_FIRMWARE` (armfir.elf) and `PRIME_TEST_INIT_DATA` (initialized
//! storage with `A/` and `C/`, copied before use); optional
//! `PRIME_TEST_OS_ROM`. Skips otherwise. Local-firmware evidence only.

use ppl_engine::session::{self, Command, Event, Lifecycle, Packet};
use std::{
    io::Write,
    process::{Child, ChildStdin, Command as Process, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

struct Session {
    child: Child,
    stdin: ChildStdin,
    events: mpsc::Receiver<Event>,
}
impl Session {
    fn send(&mut self, command: &Command) {
        session::write_command(&mut self.stdin, command).unwrap();
        self.stdin.flush().unwrap();
    }
    /// The first event `want` accepts, failing after `limit`.
    fn wait(&self, limit: Duration, what: &str, mut want: impl FnMut(&Event) -> bool) -> Event {
        let deadline = Instant::now() + limit;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.events.recv_timeout(left) {
                Ok(event) if want(&event) => return event,
                Ok(_) => {}
                Err(error) => panic!("no {what} within {limit:?}: {error}"),
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

#[test]
fn live_session_reports_lifecycle_unsupported_services_and_imports() {
    exercise_session(prime_emulator::session::LOADER_V1);
}

#[test]
fn live_session_migrates_chunk_loader_and_preserves_unicode_source() {
    exercise_session(prime_emulator::session::LOADER_V2);
}

fn exercise_session(legacy_loader: &str) {
    let (Some(firmware), Some(init)) = (
        std::env::var_os("PRIME_TEST_FIRMWARE"),
        std::env::var_os("PRIME_TEST_INIT_DATA"),
    ) else {
        ppl_diag::testing::skip("PRIME_TEST_FIRMWARE / PRIME_TEST_INIT_DATA not set");
        return;
    };
    let mut profile = match std::env::var_os("PRIME_TEST_EVIDENCE_DIR") {
        Some(root) => {
            std::fs::create_dir_all(&root).unwrap();
            tempfile::Builder::new()
                .prefix("firmware-session-")
                .tempdir_in(root)
                .unwrap()
        }
        None => tempfile::tempdir().unwrap(),
    };
    if std::env::var_os("PRIME_TEST_EVIDENCE_DIR").is_some() {
        profile.disable_cleanup(true);
        eprintln!("retained firmware profile: {}", profile.path().display());
    }
    for drive in ["A", "C"] {
        copy_tree(
            &std::path::Path::new(&init).join(drive),
            &profile.path().join(drive),
        );
    }
    // Upgrade exactly recognized session-owned legacy loader source.
    std::fs::create_dir_all(profile.path().join("C/DATA")).unwrap();
    std::fs::write(
        profile.path().join("C/DATA/ZZT_LOADER.hpprgm"),
        prime_emulator::hpprgm::build_program(legacy_loader)
            .unwrap()
            .to_bytes(),
    )
    .unwrap();
    let mut command = Process::new(env!("CARGO_BIN_EXE_prime-emulator"));
    command
        .arg("session")
        .arg("--firmware")
        .arg(&firmware)
        .arg("--data-dir")
        .arg(profile.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(std::fs::File::create(profile.path().join("session.stderr")).unwrap());
    if let Some(rom) = std::env::var_os("PRIME_TEST_OS_ROM") {
        command.arg("--os-rom").arg(rom);
    }
    let mut child = command.spawn().unwrap();
    let stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let (tx, events) = mpsc::channel();
    let (frames_tx, frames) = mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(packet) = session::read_packet(&mut stdout) {
            match packet {
                Packet::Event(e) => {
                    let _ = tx.send(e);
                }
                Packet::Frame { pixels, .. } => {
                    let _ = frames_tx.send(pixels.len());
                }
            }
        }
    });
    let mut s = Session {
        child,
        stdin,
        events,
    };
    let minute = Duration::from_secs(60);
    match s.wait(minute, "hello", |e| matches!(e, Event::Hello { .. })) {
        Event::Hello { version } => assert_eq!(version, session::VERSION),
        _ => unreachable!(),
    }
    s.wait(minute, "booting", |e| {
        matches!(
            e,
            Event::Lifecycle {
                state: Lifecycle::Booting
            }
        )
    });
    // Unsupported services are named before Ready (the boot calls them).
    let mut unsupported = Vec::new();
    s.wait(3 * minute, "ready", |e| {
        if let Event::Unsupported { id, name, .. } = e {
            unsupported.push((*id, name.clone()));
        }
        matches!(
            e,
            Event::Lifecycle {
                state: Lifecycle::Ready
            }
        )
    });
    eprintln!("unsupported services during boot: {unsupported:?}");
    assert!(
        unsupported.is_empty(),
        "calculator sessions now stop at missing OS services: {unsupported:?}"
    );
    assert_eq!(frames.recv_timeout(minute).unwrap(), session::FRAME_PIXELS);

    // Exact unchanged source reuses its verified context, while each call still
    // executes the genuine Home invocation and returns a fresh firmware result.
    for request in [4, 5] {
        let source = "EXPORT PERFSESS()\nBEGIN\n RETURN 9;\nEND;\n";
        s.send(&Command::Run {
            request,
            source: source.into(),
            entry: None,
            arguments: String::new(),
        });
        let mut started = false;
        match s.wait(4 * minute, "run result", |e| {
            if let Event::ExecutionStarted {
                request: r,
                entry,
                source_sha256,
            } = e
                && *r == request
            {
                assert!(!started, "target entry reported twice");
                assert_eq!(
                    entry, "PERFSESS",
                    "loader must not masquerade as user execution"
                );
                assert_eq!(
                    source_sha256,
                    &prime_emulator::sha256::hex(source.as_bytes())
                );
                started = true;
            }
            matches!(e, Event::Result { request:r, .. } if *r == request)
        }) {
            Event::Result {
                success,
                message,
                check,
                ..
            } => {
                assert!(success, "{message}");
                assert!(started, "genuine target entry must precede its result");
                assert!(message.contains("returned 9"), "{message}");
                assert!(check.unwrap().accepted);
            }
            _ => unreachable!(),
        }
    }
    let report: serde_json::Value = serde_json::from_slice(
        &std::fs::read(profile.path().join("ide-reports/request-5.json")).unwrap(),
    )
    .unwrap();
    assert!(
        report["timeline"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["stage"] == "reuse-prepared")
    );

    // Rerun must retain genuine program-local global state; recompiling an
    // unchanged Programs() object would incorrectly reset COUNTER each time.
    for (request, expected) in [(7, "returned 1"), (8, "returned 2")] {
        s.send(&Command::Run {
            request,
            source: "LOCAL COUNTER:=0; EXPORT INC() BEGIN COUNTER:=COUNTER+1; RETURN COUNTER; END;"
                .into(),
            entry: Some("INC".into()),
            arguments: String::new(),
        });
        match s.wait(
            4 * minute,
            "persistent program globals",
            |e| matches!(e, Event::Result { request: r, .. } if *r == request),
        ) {
            Event::Result {
                success, message, ..
            } => assert!(success && message.contains(expected), "{message}"),
            _ => unreachable!(),
        }
    }

    let source = "EXPORT M12SESS()\nBEGIN\n RETURN 9;\nEND;\n";
    s.send(&Command::Import {
        request: 1,
        name: "M12SESS".into(),
        source: source.into(),
    });
    match s.wait(4 * minute, "import result", |e| {
        matches!(e, Event::Result { request: 1, .. })
    }) {
        Event::Result {
            success, message, ..
        } => assert!(success, "{message}"),
        _ => unreachable!(),
    }
    let stored = std::fs::read(profile.path().join("C/DATA/M12SESS.hpprgm")).unwrap();
    let stored = prime_emulator::hpprgm::parse(&stored).unwrap();
    assert_eq!(stored.source().unwrap().source, source);
    // An existing name is refused before anything is written.
    s.send(&Command::Import {
        request: 2,
        name: "m12sess".into(),
        source: "EXPORT X() BEGIN END;".into(),
    });
    match s.wait(minute, "refusal", |e| {
        matches!(e, Event::Result { request: 2, .. })
    }) {
        Event::Result {
            success, message, ..
        } => {
            assert!(!success);
            assert!(message.contains("already has a program"), "{message}");
        }
        _ => unreachable!(),
    }
    let again = std::fs::read(profile.path().join("C/DATA/M12SESS.hpprgm")).unwrap();
    assert_eq!(
        prime_emulator::hpprgm::parse(&again)
            .unwrap()
            .source()
            .unwrap()
            .source,
        source
    );

    let loader = std::fs::read(profile.path().join("C/DATA/ZZT_LOADER.hpprgm")).unwrap();
    assert_eq!(
        prime_emulator::hpprgm::parse(&loader)
            .unwrap()
            .source()
            .unwrap()
            .source,
        prime_emulator::session::LOADER
    );
    // A program whose UTF-16 form exceeds one firmware byte list (10 KB).
    // Plain-text source under the .hpprgm extension (as the M10 case uses it).
    let big = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/runtime/programs/FIREWORKS_G1.hpprgm"
    ))
    .unwrap()
    .replace("\r\n", "\n");
    assert!(big.len() > 8000);
    s.send(&Command::Import {
        request: 3,
        name: "M12BIG".into(),
        source: big.clone(),
    });
    match s.wait(6 * minute, "large import", |e| {
        matches!(e, Event::Result { request: 3, .. })
    }) {
        Event::Result {
            success, message, ..
        } => assert!(success, "{message}"),
        _ => unreachable!(),
    }
    let stored = std::fs::read(profile.path().join("C/DATA/M12BIG.hpprgm")).unwrap();
    assert_eq!(
        prime_emulator::hpprgm::parse(&stored)
            .unwrap()
            .source()
            .unwrap()
            .source,
        big
    );

    // New catalog rows need not be selected for Run: the loader's exact
    // assignment already invokes the genuine firmware compiler.
    s.send(&Command::Run {
        request: 6,
        source: "EXPORT AFTERIMPORT()\nBEGIN\n // Ω 😀 \"quote\" \\slash\n RETURN 42;\nEND;\n"
            .into(),
        entry: None,
        arguments: String::new(),
    });
    match s.wait(4 * minute, "run after imports", |e| {
        matches!(e, Event::Result { request: 6, .. })
    }) {
        Event::Result {
            success,
            message,
            check,
            ..
        } => {
            assert!(success, "{message}");
            assert!(message.contains("returned 42"), "{message}");
            assert!(check.unwrap().accepted);
        }
        _ => unreachable!(),
    }

    // Catalog growth must not prevent exact diagnostics or a subsequent Run.
    for (request, source, valid) in [
        (10, "EXPORT BAD()\nBEGIN\n RETURN 1+;\nEND;\n", false),
        (11, "EXPORT AFTERBAD() BEGIN RETURN 42; END;", true),
    ] {
        s.send(&Command::Run {
            request,
            source: source.into(),
            entry: None,
            arguments: String::new(),
        });
        match s.wait(
            4 * minute,
            "post-import diagnostics",
            |e| matches!(e,Event::Result {request:r,..} if *r==request),
        ) {
            Event::Result {
                success,
                message,
                check,
                ..
            } => {
                assert_eq!(success, valid, "{message}");
                let check = check.unwrap();
                assert_eq!(check.accepted, valid);
                if valid {
                    assert!(message.contains("returned 42"), "{message}");
                } else {
                    assert_eq!(check.diagnostics[0].line, Some(3));
                }
            }
            _ => unreachable!(),
        }
    }

    // The firmware's own OFF saves its state, then the session ends.
    let settings = profile.path().join("C/DATA/cas.hpsettings");
    assert!(!settings.exists(), "nothing saved before OFF");
    s.send(&Command::PowerDown);
    s.wait(minute, "sleeping", |e| {
        matches!(
            e,
            Event::Lifecycle {
                state: Lifecycle::Sleeping
            }
        )
    });
    match s.wait(minute, "power-down status", |e| {
        matches!(e, Event::Status { message } if message.contains("saved its state and switched off") || message.starts_with("Firmware switched off, but"))
    }) {
        Event::Status { message } => {
            assert!(
                message.contains("saved its state and switched off"),
                "{message}"
            )
        }
        _ => unreachable!(),
    }
    s.wait(minute, "closed", |e| matches!(e, Event::Closed { .. }));
    assert!(
        settings.is_file(),
        "the firmware's OFF wrote its CAS settings"
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while s.child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "session did not exit");
        std::thread::sleep(Duration::from_millis(20));
    }
}
