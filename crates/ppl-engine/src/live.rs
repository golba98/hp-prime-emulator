//! Headless live firmware transport. Each caller owns an isolated calculator profile.
use crate::{
    Cancellation,
    checkpoint::{CheckpointResult, RECEIPT_VERSION},
    firmware_options::Options,
    session::{self, CheckVerdict, Command, Event, ExecutionObservation, Lifecycle},
};
use std::{
    collections::BTreeMap,
    path::Path,
    process::{Child, ChildStdin, ExitStatus},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

#[cfg(unix)]
use crate::session::Packet;
#[cfg(unix)]
use std::process::{Command as Process, Stdio};

type RunIdentity = (String, String, String);

pub struct Response {
    pub success: bool,
    pub message: String,
    pub check: Option<CheckVerdict>,
    pub execution: Option<ExecutionObservation>,
}
pub struct LiveSession {
    child: Child,
    stdin: ChildStdin,
    events: Option<mpsc::Receiver<Result<Event, String>>>,
    reader: Option<std::thread::JoinHandle<()>>,
    /// First 16 KiB and last 256 KiB of the helper's stderr.
    stderr: Arc<Mutex<crate::capture::HeadTail>>,
    stderr_reader: Option<std::thread::JoinHandle<()>>,
    /// The helper's exit status, once it is known to have exited.
    exit: Option<ExitStatus>,
    /// The last command sent (`boot` before any), for failure messages.
    operation: String,
    /// Set when the helper's output ended: every later call reports it.
    failure: Option<String>,
    spawned: Instant,
    sent: BTreeMap<u64, Option<RunIdentity>>,
    checkpoint: PendingCheckpoint,
    inspection: Option<u64>,
    started: BTreeMap<u64, (String, String)>,
    lifecycle: Lifecycle,
    executions: BTreeMap<u64, ExecutionObservation>,
    results: BTreeMap<u64, Response>,
    frame: Arc<Mutex<Option<Vec<u32>>>>,
    resume_requested: bool,
    resumed: Option<session::ResumeAttachment>,
}
impl LiveSession {
    /// `profile` must be a caller-owned disposable image, never a user calculator image.
    pub fn spawn(options: &Options, profile: &Path, cancel: &Cancellation) -> Result<Self, String> {
        Self::spawn_mode(options, profile, cancel, &[])
    }
    /// A calculator that holds only the programs already in `profile`: the
    /// session's own `ZZT_*` loaders are not stored, so the Program Catalog
    /// shows what a user would see. Managed Check, Run and Import fail.
    pub fn spawn_without_loaders(
        options: &Options,
        profile: &Path,
        cancel: &Cancellation,
    ) -> Result<Self, String> {
        Self::spawn_mode(options, profile, cancel, &["--without-loaders"])
    }
    /// Reattach to an explicitly saved whole live calculator, including its
    /// pending invocation. No boot/OFF fallback is substituted on failure.
    pub fn spawn_resuming(
        options: &Options,
        profile: &Path,
        cancel: &Cancellation,
    ) -> Result<Self, String> {
        Self::spawn_mode(options, profile, cancel, &["--resume-live"])
    }
    pub fn resumed(&self) -> Option<&session::ResumeAttachment> {
        self.resumed.as_ref()
    }
    fn spawn_mode(
        options: &Options,
        profile: &Path,
        cancel: &Cancellation,
        mode: &[&str],
    ) -> Result<Self, String> {
        #[cfg(not(unix))]
        {
            let _ = (options, profile, cancel, mode);
            Err("Firmware live sessions currently require Linux or macOS".into())
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            let resume_live = mode.contains(&"--resume-live");
            let runner = crate::firmware::discover_runner(options.runner.as_deref())?;
            crate::firmware::warn_if_stale(&runner);
            let firmware = options
                .firmware
                .as_ref()
                .ok_or("Firmware ELF is not configured")?;
            let checkpoint_firmware =
                checkpoint_fingerprint(firmware, options.os_rom.as_deref(), profile)?;
            let mut command = Process::new(&runner);
            command
                .arg("session")
                .arg("--firmware")
                .arg(firmware)
                .arg("--data-dir")
                .arg(profile)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .process_group(0);
            if let Some(rom) = &options.os_rom {
                command.arg("--os-rom").arg(rom);
            }
            command.args(mode);
            let mut child = command.spawn().map_err(|e| {
                format!("cannot start the firmware helper {}: {e}", runner.display())
            })?;
            tracing::info!(
                pid = child.id(),
                runner = %runner.display(),
                profile = %profile.display(),
                resume_live,
                "firmware session helper started"
            );
            let stdin = child.stdin.take().ok_or("No session stdin")?;
            let mut stdout = child.stdout.take().ok_or("No session stdout")?;
            let err = child.stderr.take().ok_or("No session stderr")?;
            let (stderr, stderr_reader) = crate::capture::spawn(err, 16 * 1024, 256 * 1024);
            let (tx, rx) = mpsc::sync_channel(64);
            let frame = Arc::new(Mutex::new(None));
            let capture = frame.clone();
            let reader = std::thread::spawn(move || {
                loop {
                    let event = match session::read_packet(&mut stdout) {
                        Ok(Packet::Frame { pixels, .. }) => {
                            *capture.lock().unwrap() = Some(pixels);
                            continue;
                        }
                        Ok(Packet::Event(event)) => Ok(event),
                        Err(e) => Err(e.to_string()),
                    };
                    let done = event.is_err();
                    if tx.send(event).is_err() || done {
                        break;
                    }
                }
            });
            let mut s = Self {
                child,
                stdin,
                events: Some(rx),
                reader: Some(reader),
                stderr,
                stderr_reader: Some(stderr_reader),
                exit: None,
                operation: "boot".into(),
                failure: None,
                spawned: Instant::now(),
                sent: BTreeMap::new(),
                checkpoint: PendingCheckpoint {
                    firmware: checkpoint_firmware,
                    ..Default::default()
                },
                inspection: None,
                started: BTreeMap::new(),
                lifecycle: Lifecycle::Booting,
                executions: BTreeMap::new(),
                results: BTreeMap::new(),
                frame,
                resume_requested: resume_live,
                resumed: None,
            };
            let deadline = Instant::now() + options.boot_timeout;
            let mut hello = false;
            loop {
                let event = match s.event(deadline, cancel) {
                    Ok(event) => event,
                    Err(reason) => {
                        // A helper that has exited cannot be inspected.
                        if s.failure.is_some() {
                            return Err(reason);
                        }
                        let inspection = if cancel.cancelled() {
                            None
                        } else {
                            s.inspect(u64::MAX, Duration::from_millis(250), cancel).ok()
                        };
                        return Err(match inspection {
                            Some(report) => format!(
                                "{reason}; boot inspection: {}",
                                serde_json::to_string(&report).unwrap_or_default()
                            ),
                            None => format!("{reason}; live boot inspection unavailable"),
                        });
                    }
                };
                match event {
                    Event::Hello { version } if version == session::VERSION => hello = true,
                    Event::Hello { version } => {
                        return Err(format!(
                            "Session protocol {version} of {} differs from {}; rebuild the helper (cargo build -p prime-emulator, with --release for a release ppl)",
                            runner.display(),
                            session::VERSION
                        ));
                    }
                    Event::Capabilities {
                        managed_programs: false,
                        reason,
                        ..
                    } => {
                        return Err(
                            reason.unwrap_or("Managed firmware observations unavailable".into())
                        );
                    }
                    Event::Lifecycle {
                        state: Lifecycle::Ready,
                    } if hello && !resume_live => {
                        tracing::debug!(
                            pid = s.child.id(),
                            boot_ms = s.spawned.elapsed().as_millis() as u64,
                            "firmware session ready"
                        );
                        return Ok(s);
                    }
                    Event::LiveResumed { .. } if hello && resume_live => {
                        tracing::debug!(
                            pid = s.child.id(),
                            boot_ms = s.spawned.elapsed().as_millis() as u64,
                            "firmware session resumed"
                        );
                        return Ok(s);
                    }
                    Event::Closed { message } | Event::Error { message } => return Err(message),
                    _ => {}
                }
            }
        }
    }
    pub fn send(&mut self, command: &Command) -> Result<(), String> {
        let request = standard_request_id(command)?;
        if self.checkpoint.id.is_some() {
            return Err("A typed checkpoint request is pending".into());
        }
        if let Some(id) = request {
            if self
                .resumed
                .as_ref()
                .is_some_and(|attachment| id < attachment.next_request)
            {
                return Err("Request ID precedes the restored session request floor".into());
            }
            if self.sent.len() + self.results.len() >= 8
                || self.sent.contains_key(&id)
                || self.results.contains_key(&id)
            {
                return Err("Duplicate request or pending live request bound exceeded".into());
            }
        }
        self.operation = command_name(command);
        if let Err(error) = session::write_command(&mut self.stdin, command) {
            return Err(self.helper_failed(&error.to_string()));
        }
        tracing::debug!(request = ?request, command = %self.operation, "firmware session command");
        if let Some(id) = request {
            let expected = if let Command::RunStored {
                name,
                source_sha256,
                entry,
                ..
            } = command
            {
                Some((name.clone(), source_sha256.clone(), entry.clone()))
            } else {
                None
            };
            self.sent.insert(id, expected);
        }
        Ok(())
    }
    fn validate_event(&mut self, event: &Event) -> Result<(), String> {
        match event {
            Event::LiveResumed { attachment } => {
                attachment.environment.validate()?;
                if !self.resume_requested
                    || self.resumed.is_some()
                    || !self.sent.is_empty()
                    || attachment.pending.len() > 8
                    || attachment.next_request == 0
                {
                    return Err("Unexpected or invalid live-resume attachment".into());
                }
                let mut requests = BTreeMap::new();
                for pending in &attachment.pending {
                    if pending.request >= attachment.next_request
                        || requests.contains_key(&pending.request)
                        || pending
                            .source
                            .as_ref()
                            .map(|s| crate::source::hash(s.as_bytes()))
                            != pending.source_sha256
                        || pending.program.is_some()
                            && (!pending.run
                                || pending.entry.is_none()
                                || pending.source_sha256.is_none())
                        || pending.execution_started && !pending.run
                    {
                        return Err("Live-resume pending request identity/floor mismatch".into());
                    }
                    requests.insert(
                        pending.request,
                        pending.program.as_ref().map(|program| {
                            (
                                program.clone(),
                                pending.source_sha256.clone().unwrap(),
                                pending.entry.clone().unwrap(),
                            )
                        }),
                    );
                }
                self.sent = requests;
                for pending in &attachment.pending {
                    if pending.execution_started {
                        self.started.insert(
                            pending.request,
                            (
                                pending
                                    .source_sha256
                                    .clone()
                                    .ok_or("Started resume operation lacks source")?,
                                pending
                                    .entry
                                    .clone()
                                    .ok_or("Started resume operation lacks entry")?,
                            ),
                        );
                    }
                }
                self.lifecycle = attachment.lifecycle;
                self.resumed = Some(attachment.clone());
            }
            Event::Inspection { request, report } => {
                verify_inspection(self.inspection, *request, report, &self.checkpoint.firmware)?;
            }
            Event::Checkpoint { id, result } => self.checkpoint.accept(*id, result)?,
            Event::Lifecycle { state } => self.lifecycle = *state,
            Event::Execution {
                request,
                program,
                source_sha256,
                observation,
            } => {
                verify_execution(
                    self.sent.get(request).and_then(|e| e.as_ref()),
                    program,
                    source_sha256,
                    observation,
                )?;
                if self.executions.contains_key(request) || self.results.contains_key(request) {
                    return Err("Duplicate execution result".into());
                }
            }
            Event::ExecutionStarted {
                request,
                source_sha256,
                entry,
            } => {
                let expected = self
                    .sent
                    .get(request)
                    .ok_or("Unsolicited execution-start request")?;
                if let Some((_, hash, name)) = expected
                    && (source_sha256 != hash || entry != name)
                {
                    return Err("Execution-start identity mismatch".into());
                }
            }
            Event::Result {
                request, success, ..
            } => {
                let expected = finish_request(&mut self.sent, *request)?;
                if *success && expected.is_some() && !self.executions.contains_key(request) {
                    return Err("Successful RunStored lacks structured execution evidence".into());
                }
            }
            _ => {}
        }
        Ok(())
    }
    pub fn event(&mut self, deadline: Instant, cancel: &Cancellation) -> Result<Event, String> {
        loop {
            if cancel.cancelled() {
                return Err("Live firmware operation cancelled".into());
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err("Live firmware operation timed out".into());
            }
            if let Some(failure) = &self.failure {
                return Err(failure.clone());
            }
            match self
                .events
                .as_ref()
                .ok_or("Session closed")?
                .recv_timeout(remaining.min(Duration::from_millis(50)))
            {
                Ok(Ok(event)) => {
                    self.validate_event(&event)?;
                    return Ok(event);
                }
                Ok(Err(reason)) => return Err(self.helper_failed(&reason)),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(self.helper_failed("session output closed"));
                }
            }
        }
    }
    /// Saves firmware-owned persistent files; never serializes a live CPU.
    /// Wake=true additionally waits for the helper's Ready lifecycle before returning.
    pub fn checkpoint(
        &mut self,
        id: u64,
        wake: bool,
        timeout: Duration,
        cancel: &Cancellation,
    ) -> Result<CheckpointResult, String> {
        if cancel.cancelled() || timeout.is_zero() {
            return Err("Checkpoint cancelled or deadline is empty; no command sent".into());
        }
        self.checkpoint.begin(
            id,
            !self.sent.is_empty() || !self.results.is_empty() || !self.executions.is_empty(),
        )?;
        let outcome = (|| {
            session::write_command(&mut self.stdin, &Command::Checkpoint { id, wake })
                .map_err(|e| e.to_string())?;
            let deadline = Instant::now() + timeout;
            let mut saved = None;
            loop {
                match self.event(deadline, cancel)? {
                    Event::Checkpoint { result, .. } => {
                        if wake
                            && matches!(result, CheckpointResult::Saved { .. })
                            && self.lifecycle != Lifecycle::Ready
                        {
                            saved = Some(result);
                        } else {
                            return Ok(result);
                        }
                    }
                    Event::Lifecycle {
                        state: Lifecycle::Ready,
                    } if saved.is_some() => return Ok(saved.take().unwrap()),
                    Event::Closed { message } | Event::Error { message } => return Err(message),
                    _ => {}
                }
            }
        })();
        self.checkpoint.id = None;
        outcome
    }
    /// Nonmutating live diagnostics; CPU restoration is explicitly unavailable.
    pub fn inspect(
        &mut self,
        id: u64,
        timeout: Duration,
        cancel: &Cancellation,
    ) -> Result<crate::inspection::SessionInspection, String> {
        if self.inspection.is_some()
            || self.checkpoint.id.is_some()
            || self.sent.contains_key(&id)
            || self.results.contains_key(&id)
            || timeout.is_zero()
            || cancel.cancelled()
        {
            return Err(
                "Inspection request is duplicate, cancelled or conflicts with a checkpoint".into(),
            );
        }
        self.inspection = Some(id);
        let result = (|| {
            session::write_command(&mut self.stdin, &Command::Inspect { request: id })
                .map_err(|e| e.to_string())?;
            let deadline = Instant::now() + timeout;
            loop {
                match self.event(deadline, cancel)? {
                    Event::Inspection { report, .. } => return Ok(*report),
                    Event::Execution {
                        request,
                        observation,
                        ..
                    } => {
                        self.executions.insert(request, *observation);
                    }
                    Event::ExecutionStarted {
                        request,
                        source_sha256,
                        entry,
                    } => {
                        self.started.insert(request, (source_sha256, entry));
                    }
                    Event::Result {
                        request,
                        success,
                        message,
                        check,
                    } => {
                        let execution = self.executions.remove(&request);
                        self.results.insert(
                            request,
                            Response {
                                success,
                                message,
                                check,
                                execution,
                            },
                        );
                    }
                    Event::Closed { message } | Event::Error { message } => return Err(message),
                    _ => {}
                }
            }
        })();
        self.inspection = None;
        result
    }
    pub fn request(
        &mut self,
        id: u64,
        command: &Command,
        timeout: Duration,
        cancel: &Cancellation,
    ) -> Result<Response, String> {
        self.send(command)?;
        self.await_result(id, timeout, cancel)
    }
    pub fn await_result(
        &mut self,
        id: u64,
        timeout: Duration,
        cancel: &Cancellation,
    ) -> Result<Response, String> {
        if let Some(result) = self.results.remove(&id) {
            self.started.remove(&id);
            return Ok(result);
        }
        let waited = Instant::now();
        let deadline = waited + timeout;
        loop {
            match self.event(deadline, cancel)? {
                Event::Execution {
                    request,
                    observation,
                    ..
                } => {
                    if self.executions.insert(request, *observation).is_some() {
                        return Err("Duplicate execution result".into());
                    }
                }
                Event::Result {
                    request,
                    success,
                    message,
                    check,
                } => {
                    let result = Response {
                        success,
                        message,
                        check,
                        execution: self.executions.remove(&request),
                    };
                    if request == id {
                        tracing::debug!(
                            request = id,
                            success,
                            waited_ms = waited.elapsed().as_millis() as u64,
                            "firmware session result"
                        );
                        return Ok(result);
                    }
                    self.results.insert(request, result);
                }
                Event::Closed { message } | Event::Error { message } => return Err(message),
                _ => {}
            }
        }
    }
    pub fn await_started(
        &mut self,
        id: u64,
        source_hash: &str,
        entry: &str,
        timeout: Duration,
        cancel: &Cancellation,
    ) -> Result<(), String> {
        if let Some((hash, actual_entry)) = self.started.remove(&id) {
            return if hash == source_hash && actual_entry == entry {
                Ok(())
            } else {
                Err("Cached execution-start identity mismatch".into())
            };
        }
        let deadline = Instant::now() + timeout;
        loop {
            match self.event(deadline, cancel)? {
                Event::ExecutionStarted {
                    request,
                    source_sha256,
                    entry: actual,
                } if request == id => {
                    if source_sha256 != source_hash || actual != entry {
                        return Err("Started execution identity mismatch".into());
                    }
                    return Ok(());
                }
                Event::Execution {
                    request,
                    observation,
                    ..
                } => {
                    let entered = request == id && observation.body_entered;
                    if observation.runtime["invocations"][0]["source_sha256"] != source_hash
                        || observation.entry != entry
                    {
                        return Err("Execution identity mismatch".into());
                    }
                    self.executions.insert(request, *observation);
                    if entered {
                        return Ok(());
                    }
                }
                Event::Result {
                    request,
                    success,
                    message,
                    check,
                } if request == id => {
                    let execution = self.executions.remove(&id);
                    let entered = execution.as_ref().is_some_and(|o| o.body_entered);
                    self.results.insert(
                        id,
                        Response {
                            success,
                            message: message.clone(),
                            check,
                            execution,
                        },
                    );
                    if entered {
                        return Ok(());
                    }
                    return Err(format!("Program did not enter its body: {message}"));
                }
                Event::Closed { message } | Event::Error { message } => return Err(message),
                _ => {}
            }
        }
    }
    pub fn frame(&self) -> Option<Vec<u32>> {
        self.frame.lock().unwrap().clone()
    }
    /// Ends the session as dropping it does (the helper is killed if it is
    /// still running) and returns its complete captured stderr.
    pub fn finish(self) -> String {
        let stderr = self.stderr.clone();
        drop(self);
        stderr.lock().map(|c| c.text()).unwrap_or_default()
    }
    /// The helper's process id.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }
    /// The helper's stderr so far: its first 16 KiB and last 256 KiB, with
    /// the size of any gap marked between them.
    pub fn helper_stderr(&self) -> String {
        self.stderr.lock().map(|c| c.text()).unwrap_or_default()
    }
    /// The helper's exit status, if it has exited.
    pub fn exit_status(&mut self) -> Option<ExitStatus> {
        if self.exit.is_none() {
            if let Ok(Some(status)) = self.child.try_wait() {
                self.exit = Some(status);
            }
        }
        self.exit
    }
    /// Waits up to `limit` for the helper to exit.
    fn wait_exit(&mut self, limit: Duration) -> Option<ExitStatus> {
        let deadline = Instant::now() + limit;
        loop {
            if let Some(status) = self.exit_status() {
                return Some(status);
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    /// Turns the end of the helper's output into a readable error: how it
    /// exited, during which command, and the end of its stderr. Every later
    /// call returns the same message.
    fn helper_failed(&mut self, reason: &str) -> String {
        if let Some(failure) = &self.failure {
            return failure.clone();
        }
        let status = self.wait_exit(Duration::from_millis(250));
        if status.is_some() {
            // Let the stderr reader take the last bytes the helper wrote.
            let until = Instant::now() + Duration::from_millis(250);
            while self
                .stderr_reader
                .as_ref()
                .is_some_and(|reader| !reader.is_finished())
                && Instant::now() < until
            {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let mut message = match status {
            Some(status) => format!(
                "firmware helper exited ({status}) during {}",
                self.operation
            ),
            None => format!(
                "firmware session failed during {}: {reason}",
                self.operation
            ),
        };
        tracing::warn!(pid = self.child.id(), operation = %self.operation, %reason, "{message}");
        let tail = self
            .stderr
            .lock()
            .map(|c| c.last_lines(20))
            .unwrap_or_default();
        if !tail.is_empty() {
            message.push_str("; last stderr:\n");
            message.push_str(&tail);
        }
        self.failure = Some(message.clone());
        message
    }
    pub fn power_down(&mut self, timeout: Duration, cancel: &Cancellation) -> Result<(), String> {
        self.send(&Command::PowerDown)?;
        let deadline = Instant::now() + timeout;
        let mut sleeping = self.lifecycle == Lifecycle::Sleeping;
        loop {
            match self.event(deadline, cancel)? {
                Event::Lifecycle {
                    state: Lifecycle::Sleeping,
                } => sleeping = true,
                Event::Closed { .. } if sleeping => return Ok(()),
                Event::Closed { message } | Event::Error { message } => return Err(message),
                _ => {}
            }
        }
    }
}
/// Must match helper bootstrap: the receipt binds the ELF, optional ROM and
/// profile resource payload, not a filename or ELF-only version label.
fn verify_inspection(
    expected: Option<u64>,
    id: u64,
    report: &crate::inspection::SessionInspection,
    resource: &str,
) -> Result<(), String> {
    if expected != Some(id)
        || report.version != crate::inspection::VERSION
        || report.resource_identity.as_deref() != Some(resource)
        || report.owners.len() > 128
        || report.readiness.blockers.len() > 32
        || report.readiness.live_restore_ready
            && (!report.readiness.memory_gate_acquired
                || !report.readiness.owners_paused
                || report.readiness.active_engines != 0
                || report.readiness.parked_native_callbacks != 0
                || !report.readiness.blockers.is_empty()
                || !report.owners.iter().any(|o| {
                    o.thread_id == 0 && o.phase == crate::inspection::OwnerPhase::Boundary
                })
                || report.owners.iter().any(|o| {
                    o.phase != crate::inspection::OwnerPhase::Exited
                        && (o.phase != crate::inspection::OwnerPhase::Boundary
                            || o.acknowledged_epoch == 0)
                })
                || [
                    "kernel_component",
                    "managed_component",
                    "producer_component",
                ]
                .iter()
                .any(|component| report.resources[component]["captured"] != true))
    {
        return Err(
            "Inspection identity, version, bounds or incoherent live-restore readiness".into(),
        );
    }
    Ok(())
}
#[cfg(any(unix, test))]
fn checkpoint_fingerprint(
    firmware: &Path,
    rom: Option<&Path>,
    profile: &Path,
) -> Result<String, String> {
    let mut identity = std::fs::read(firmware).map_err(|e| e.to_string())?;
    if let Some(rom) = rom {
        identity.extend(std::fs::read(rom).map_err(|e| e.to_string())?);
    }
    let resource = profile.join("A/programs/misc/armfir.dat");
    if resource.exists() {
        identity.extend(
            crate::source::hash(&std::fs::read(resource).map_err(|e| e.to_string())?).as_bytes(),
        );
    } else {
        identity.extend(b"no-armfir.dat");
    }
    Ok(crate::source::hash(&identity))
}
fn standard_request_id(command: &Command) -> Result<Option<u64>, String> {
    Ok(match command {
        Command::Inspect { .. } => {
            return Err("Use LiveSession::inspect for typed inspection results".into());
        }
        Command::Checkpoint { .. } => {
            return Err("Use LiveSession::checkpoint for typed checkpoint results".into());
        }
        Command::SaveLive { request }
        | Command::LoadSource { request, .. }
        | Command::Compile { request, .. }
        | Command::DirectCheck { request, .. }
        | Command::Run { request, .. }
        | Command::Import { request, .. }
        | Command::StoreProgram { request, .. }
        | Command::RunStored { request, .. }
        | Command::ScenarioInput { request, .. }
        | Command::ReleaseInput { request } => Some(*request),
        _ => None,
    })
}
#[derive(Default)]
struct PendingCheckpoint {
    id: Option<u64>,
    firmware: String,
}
impl PendingCheckpoint {
    fn begin(&mut self, id: u64, other_pending: bool) -> Result<(), String> {
        if self.id.is_some() || other_pending {
            return Err("Await pending calculator requests before checkpointing".into());
        }
        self.id = Some(id);
        Ok(())
    }
    fn accept(&mut self, id: u64, result: &CheckpointResult) -> Result<(), String> {
        if self.id != Some(id) {
            return Err("Unsolicited or duplicate checkpoint response id".into());
        }
        if let CheckpointResult::Saved { receipt } = result {
            let hash = |text: &str| text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit());
            if receipt.version != RECEIPT_VERSION
                || receipt.restores_cpu
                || receipt.restores_framebuffer
                || receipt.generation.is_empty()
                || receipt.generation.len() > 256
                || !hash(&receipt.firmware)
                || receipt.firmware != self.firmware
                || !hash(&receipt.manifest_sha256)
                || receipt.bytes > 256 * 1024 * 1024
                || receipt.files > 100_000
            {
                return Err("Checkpoint receipt is incompatible, malformed or claims unsupported live state".into());
            }
        }
        self.id = None;
        Ok(())
    }
}
fn finish_request(
    sent: &mut BTreeMap<u64, Option<RunIdentity>>,
    request: u64,
) -> Result<Option<RunIdentity>, String> {
    sent.remove(&request)
        .ok_or_else(|| "Unsolicited or duplicate terminal request".into())
}
fn verify_execution(
    expected: Option<&RunIdentity>,
    program: &str,
    hash: &str,
    observation: &ExecutionObservation,
) -> Result<(), String> {
    let (wanted_program, wanted_hash, wanted_entry) =
        expected.ok_or("Unsolicited execution request")?;
    if program != wanted_program
        || hash != wanted_hash
        || observation.entry != *wanted_entry
        || observation.runtime["invocations"][0]["source_sha256"] != *wanted_hash
    {
        return Err(
            "Execution program/source/entry envelope differs from the exact request".into(),
        );
    }
    Ok(())
}

impl Drop for LiveSession {
    fn drop(&mut self) {
        self.events.take();
        let pid = self.child.id();
        let exited_by_itself = self.exit_status();
        #[cfg(unix)]
        crate::firmware::kill_process_group(pid);
        let _ = self.child.kill();
        let status = self.child.wait().ok();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        if let Some(stderr) = self.stderr_reader.take() {
            let _ = stderr.join();
        }
        let omitted = self.stderr.lock().map(|c| c.omitted()).unwrap_or(0);
        tracing::debug!(
            pid,
            status = ?exited_by_itself.or(status),
            stopped_by_us = exited_by_itself.is_none(),
            lifetime_ms = self.spawned.elapsed().as_millis() as u64,
            stderr_omitted = omitted,
            "firmware session helper stopped"
        );
    }
}
/// The command's tag as the protocol names it (`run_stored`, `key`, …).
fn command_name(command: &Command) -> String {
    serde_json::to_value(command)
        .ok()
        .and_then(|value| value.get("command")?.as_str().map(str::to_owned))
        .unwrap_or_else(|| "command".into())
}
/// Copies initialized resources, rejecting links and leaving the original image untouched.
pub fn copy_profile(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(from).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_symlink() {
            return Err(format!(
                "Profile contains symbolic link {}",
                entry.path().display()
            ));
        }
        if kind.is_dir() {
            copy_profile(&entry.path(), &to.join(entry.file_name()))?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), to.join(entry.file_name())).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
#[cfg(test)]
mod inspection_tests {
    use super::*;
    fn report() -> crate::inspection::SessionInspection {
        crate::inspection::SessionInspection {
            version: 1,
            resource_identity: Some("resource".into()),
            lifecycle: Lifecycle::Ready,
            readiness: crate::inspection::SnapshotReadiness {
                memory_gate_acquired: false,
                owners_paused: false,
                active_engines: 1,
                parked_native_callbacks: 1,
                live_restore_ready: false,
                blockers: vec!["native_callback".into()],
            },
            owners: vec![],
            resources: serde_json::json!({}),
            diagnostics: serde_json::json!({}),
        }
    }
    #[test]
    fn inspections_bind_request_resources_and_require_a_coherent_portable_boundary() {
        let mut r = report();
        assert!(verify_inspection(Some(7), 7, &r, "resource").is_ok());
        assert!(verify_inspection(None, 7, &r, "resource").is_err());
        assert!(verify_inspection(Some(8), 7, &r, "resource").is_err());
        assert!(verify_inspection(Some(7), 7, &r, "wrong").is_err());
        r.readiness.live_restore_ready = true;
        assert!(verify_inspection(Some(7), 7, &r, "resource").is_err());
        r.readiness.memory_gate_acquired = true;
        r.readiness.owners_paused = true;
        r.readiness.active_engines = 0;
        r.readiness.parked_native_callbacks = 0;
        r.readiness.blockers.clear();
        r.owners = vec![
            serde_json::from_value(
                serde_json::json!({"thread_id":0,"phase":"boundary","acknowledged_epoch":1}),
            )
            .unwrap(),
        ];
        r.resources = serde_json::json!({"kernel_component":{"captured":true},"managed_component":{"captured":true},"producer_component":{"captured":true}});
        assert!(verify_inspection(Some(7), 7, &r, "resource").is_ok());
        r.owners[0].acknowledged_epoch = 0;
        assert!(verify_inspection(Some(7), 7, &r, "resource").is_err());
        r.readiness.live_restore_ready = false;
        let owner = serde_json::from_value(
            serde_json::json!({"thread_id":0,"phase":"boundary","acknowledged_epoch":0}),
        )
        .unwrap();
        r.owners = vec![owner; 129];
        assert!(verify_inspection(Some(7), 7, &r, "resource").is_err());
    }
    #[test]
    fn inspections_require_their_own_waiter_and_known_version() {
        assert!(standard_request_id(&Command::Inspect { request: 7 }).is_err());
        let mut r = report();
        r.version = 99;
        assert!(verify_inspection(Some(7), 7, &r, "resource").is_err());
    }
}

#[cfg(test)]
mod identity_tests {
    use super::*;

    #[test]
    fn receipt_identity_binds_actual_firmware_rom_and_resource_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let fw = dir.path().join("elf");
        let rom = dir.path().join("rom");
        let resource = dir.path().join("A/programs/misc/armfir.dat");
        std::fs::create_dir_all(resource.parent().unwrap()).unwrap();
        std::fs::write(&fw, b"firmware").unwrap();
        std::fs::write(&rom, b"rom").unwrap();
        std::fs::write(&resource, b"resources").unwrap();
        let original = checkpoint_fingerprint(&fw, Some(&rom), dir.path()).unwrap();
        let mut bytes = b"firmwarerom".to_vec();
        bytes.extend(crate::source::hash(b"resources").as_bytes());
        assert_eq!(original, crate::source::hash(&bytes));
        std::fs::write(&fw, b"different").unwrap();
        assert_ne!(
            original,
            checkpoint_fingerprint(&fw, Some(&rom), dir.path()).unwrap()
        );
        std::fs::write(&fw, b"firmware").unwrap();
        std::fs::write(&resource, b"different").unwrap();
        assert_ne!(
            original,
            checkpoint_fingerprint(&fw, Some(&rom), dir.path()).unwrap()
        );
    }
    fn checkpoint_receipt() -> CheckpointResult {
        use crate::checkpoint::{CheckpointKind, CheckpointReceipt, CheckpointSafePoint};
        CheckpointResult::Saved {
            receipt: CheckpointReceipt {
                version: RECEIPT_VERSION,
                kind: CheckpointKind::FirmwarePersistence,
                safe_point: CheckpointSafePoint::FirmwareOff,
                generation: "generation-001".into(),
                firmware: "a".repeat(64),
                manifest_sha256: "b".repeat(64),
                bytes: 128,
                files: 1,
                restores_cpu: false,
                restores_framebuffer: false,
            },
        }
    }
    #[test]
    fn checkpoints_use_a_dedicated_bounded_correlated_reply() {
        assert!(
            standard_request_id(&Command::Checkpoint { id: 7, wake: false })
                .unwrap_err()
                .contains("LiveSession::checkpoint")
        );
        let mut pending = PendingCheckpoint {
            firmware: "a".repeat(64),
            ..Default::default()
        };
        assert!(pending.begin(7, true).is_err());
        pending.begin(7, false).unwrap();
        assert!(pending.begin(8, false).is_err());
        assert!(pending.accept(8, &checkpoint_receipt()).is_err());
        assert_eq!(pending.id, Some(7));
        pending.accept(7, &checkpoint_receipt()).unwrap();
        assert!(pending.accept(7, &checkpoint_receipt()).is_err());
        pending.begin(8, false).unwrap();
        pending
            .accept(
                8,
                &CheckpointResult::Deferred {
                    reason: "busy".into(),
                },
            )
            .unwrap();
    }
    #[test]
    fn checkpoint_receipts_cannot_claim_live_cpu_or_accept_corruption() {
        for mutation in 0..7 {
            let mut result = checkpoint_receipt();
            let CheckpointResult::Saved { receipt } = &mut result else {
                unreachable!()
            };
            match mutation {
                0 => receipt.version += 1,
                1 => receipt.restores_cpu = true,
                2 => receipt.restores_framebuffer = true,
                3 => receipt.manifest_sha256 = "not-a-hash".into(),
                4 => receipt.generation = "x".repeat(257),
                5 => receipt.bytes = 256 * 1024 * 1024 + 1,
                _ => receipt.firmware = "c".repeat(64),
            }
            let mut pending = PendingCheckpoint {
                firmware: "a".repeat(64),
                ..Default::default()
            };
            pending.begin(1, false).unwrap();
            assert!(pending.accept(1, &result).is_err());
        }
    }
    fn observed() -> ExecutionObservation {
        ExecutionObservation {
            status: "completed".into(),
            binding: "stored_source_dispatch".into(),
            entry: "ENTRY".into(),
            body_entered: true,
            completed: true,
            return_value: Some(serde_json::json!({"type":"real","value":"1"})),
            return_representation: serde_json::Value::Null,
            output: vec![],
            diagnostics: vec![],
            runtime: serde_json::json!({"invocations":[{"source_sha256":"hash"}]}),
            image: None,
        }
    }
    #[test]
    fn duplicate_and_unsolicited_terminal_ids_are_rejected() {
        let mut sent = BTreeMap::from([(7, None)]);
        assert!(finish_request(&mut sent, 7).is_ok());
        assert!(finish_request(&mut sent, 7).is_err());
        assert!(finish_request(&mut sent, 99).is_err());
    }
    #[test]
    fn wrong_program_source_entry_and_unsolicited_request_are_rejected() {
        let expected = ("ZZT_RIGHT".into(), "hash".into(), "ENTRY".into());
        assert!(verify_execution(Some(&expected), "ZZT_RIGHT", "hash", &observed()).is_ok());
        assert!(verify_execution(Some(&expected), "ZZT_WRONG", "hash", &observed()).is_err());
        assert!(verify_execution(Some(&expected), "ZZT_RIGHT", "wrong", &observed()).is_err());
        assert!(verify_execution(None, "ZZT_RIGHT", "hash", &observed()).is_err());
        let mut wrong = observed();
        wrong.entry = "OTHER".into();
        assert!(verify_execution(Some(&expected), "ZZT_RIGHT", "hash", &wrong).is_err());
    }
}

#[cfg(all(test, unix))]
mod failure_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A helper that greets, writes to stderr and exits with code 3: the
    /// error names the exit status, the operation and the end of stderr.
    #[test]
    fn a_helper_that_exits_during_boot_is_reported_with_status_and_stderr() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let firmware = root.join("fw.elf");
        std::fs::write(&firmware, b"not firmware").unwrap();
        let mut hello = Vec::new();
        session::write_event(
            &mut hello,
            &Event::Hello {
                version: session::VERSION,
            },
        )
        .unwrap();
        std::fs::write(root.join("hello.bin"), hello).unwrap();
        let helper = root.join("fake helper");
        std::fs::write(
            &helper,
            "#!/bin/sh\n\
             cat \"$(dirname \"$0\")/hello.bin\"\n\
             i=0; while [ $i -lt 30 ]; do echo \"noise line $i\" >&2; i=$((i+1)); done\n\
             echo 'fatal: pretend fault at pc=0x00001234' >&2\n\
             exit 3\n",
        )
        .unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).unwrap();
        let profile = root.join("profile");
        std::fs::create_dir_all(&profile).unwrap();
        let options = Options {
            runner: Some(helper),
            firmware: Some(firmware),
            boot_timeout: Duration::from_secs(20),
            ..Default::default()
        };
        let error = match LiveSession::spawn(&options, &profile, &Cancellation::default()) {
            Ok(_) => panic!("the fake helper cannot become ready"),
            Err(error) => error,
        };
        assert!(error.contains("exit status: 3"), "{error}");
        assert!(error.contains("during boot"), "{error}");
        assert!(
            error.contains("fatal: pretend fault at pc=0x00001234"),
            "{error}"
        );
        // Only the last twenty lines.
        assert!(!error.contains("noise line 0\n"), "{error}");
        assert!(!error.contains("failed to fill whole buffer"), "{error}");
    }
}
