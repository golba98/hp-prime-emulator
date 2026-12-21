//! Emulator orchestration: firmware load, memory setup, CPU start, the
//! limit-bounded run loop, heartbeat detection, and the run report.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::display::{Frame, LcdView};
use crate::engine::{CpuThread, FaultReport, StopReason};
use crate::firmware::{ElfImage, OsRom, regions};
use crate::memory::GuestMemory;
use crate::script::{CaptureRecord, ScriptConfig, ScriptDriver, ScriptReport, Tick};
use crate::services::pe;
use crate::services::{Registry, SharedState, UnsupportedPolicy, handlers, names};
use crate::sha256::Sha256;
use crate::trace::{TraceConfig, TraceHub};

/// Startup stack for the main thread. Reference: `MEM_STACK_SIZE` (4 MiB),
/// allocated from the dynamic heap (PrimU2 `Thread::Thread`).
pub const MAIN_STACK_SIZE: usize = 0x40_0000;
mod restore;

#[derive(Clone, Debug)]
pub struct RunConfig {
    pub firmware_path: PathBuf,
    /// Explicitly restore a compatible full live archive instead of booting.
    pub resume_live: bool,
    /// Optional `PRIME_OS.ROM`; mapped inert (reference behavior) when given,
    /// mapped zeroed when not.
    pub os_rom_path: Option<PathBuf>,
    /// Host directory serving the guest drive letters.
    pub data_dir: PathBuf,
    /// Experimental allocation budget, not total physical RAM. Mapping stays 256 MiB.
    pub heap_budget_bytes: Option<usize>,
    /// Guest-visible path of the firmware image (drive-letter form).
    pub firmware_guest_path: String,
    /// Instructions per `emu_start` slice.
    pub slice_instructions: usize,
    /// Total instruction budget.
    pub max_instructions: u64,
    /// Wall-clock budget in seconds.
    pub max_seconds: f64,
    pub on_unsupported: UnsupportedPolicy,
    /// Minimum GetEvent-with-input returns before declaring a heartbeat.
    pub heartbeat_min_events: u32,
    /// Main-owner instructions that must also be counted before a heartbeat
    /// is declared (0 = none). The count holds whole uninterrupted slices
    /// only, so how far it has got when the events arrive depends on the
    /// host's speed; a run that needs it as evidence waits for it here.
    pub heartbeat_min_instructions: u64,
    /// Inject one key press every N ms (None = no injection).
    pub inject_key: Option<(u16, u64)>,
    /// Virtual IRQ tick interval in ms (large = effectively disabled).
    pub irq_tick_ms: u64,
    /// Guest write watchpoints (addr, size) for diagnostics.
    pub watches: Vec<(u32, u32)>,
    pub trace: TraceConfig,
    /// Scripted keys (M4): run until the script completes instead of
    /// stopping at the heartbeat.
    pub script: Option<ScriptConfig>,
    /// Save the final framebuffer here (PNG).
    pub screenshot: Option<PathBuf>,
    /// Count framebuffer stores and their guest PCs (slows execution).
    pub lcd_watch: bool,
    /// Snapshot the data directory before and after the run and report
    /// what the firmware created, changed or deleted.
    pub storage_diff: bool,
    /// Deliver the periodic UI timer events through GetEvent (reference
    /// cadence); the interactive UI needs them. `false` reproduces the M3
    /// heartbeat runs exactly (input-only GetEvent).
    pub ui_timers: bool,
    pub program: Option<crate::runprog::Plan>,
}

impl Default for RunConfig {
    fn default() -> Self {
        RunConfig {
            firmware_path: PathBuf::new(),
            resume_live: false,
            os_rom_path: None,
            data_dir: PathBuf::from("prime_data"),
            firmware_guest_path: "A:\\programs\\misc\\armfir.elf".to_owned(),
            heap_budget_bytes: None,
            slice_instructions: 200_000,
            max_instructions: 20_000_000,
            max_seconds: 30.0,
            on_unsupported: UnsupportedPolicy::Stop,
            heartbeat_min_events: 3,
            heartbeat_min_instructions: 0,
            inject_key: None,
            irq_tick_ms: 10,
            watches: Vec::new(),
            trace: TraceConfig::default(),
            script: None,
            screenshot: None,
            lcd_watch: false,
            storage_diff: false,
            // Off by default (M3 behaviour); key scripts turn it on.
            ui_timers: false,
            program: None,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ThreadInfo {
    pub tid: u32,
    pub instructions: u64,
}

#[derive(Debug, Serialize)]
pub struct CallSiteInfo {
    pub id: u32,
    pub name: Option<String>,
    pub caller_pc: u32,
    pub calls: u64,
}

#[derive(Debug, Serialize)]
pub struct RunReport {
    pub firmware: String,
    pub firmware_sha256: Option<String>,
    pub entry: u32,
    pub segments: Vec<SegmentInfo>,
    pub initial_sp: u32,
    pub outcome: String,
    /// Human-readable evidence for the outcome; empty on config errors.
    pub evidence: String,
    pub instructions: u64,
    pub elapsed_secs: f64,
    pub last_pc: u32,
    pub svc_calls_total: u64,
    pub used_services: Vec<UsedService>,
    pub unsupported_hits: Vec<UnsupportedHit>,
    pub fault: Option<FaultJson>,
    pub heartbeat: Option<HeartbeatJson>,
    /// Per-guest-thread instruction counters (liveness evidence).
    pub threads: Vec<ThreadInfo>,
    /// Virtual IRQ deliveries per IRQ number.
    pub irq_delivered: Vec<(u32, u64)>,
    /// Top repeating SVC call sites (heartbeat / stall analysis).
    pub top_call_sites: Vec<CallSiteInfo>,
    /// Independent M4 outcomes (none implies another).
    pub outcomes: Outcomes,
    /// Framebuffer, captures and scripted-input evidence.
    pub display: DisplayReport,
    /// `--storage-diff`: files the run created, changed or deleted.
    pub storage: Option<crate::storage::StorageDiff>,
    /// `--trace-fs`: every guest file-service call (bounded).
    pub fs_events: Vec<serde_json::Value>,
    pub fs_events_dropped: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compiler: Option<crate::compiler::CompilerTrace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime: Option<crate::runtime::RuntimeTrace>,
}

/// Independent outcomes: `None` = not attempted in this run.
#[derive(Debug, Serialize)]
pub struct Outcomes {
    /// The firmware ran without a guest fault or strict-policy stop.
    pub firmware_execution: bool,
    /// The framebuffer was located and read.
    pub framebuffer_capture: Option<bool>,
    /// Every scripted key was delivered to the guest by GetEvent.
    pub input_delivery: Option<bool>,
    /// Every scripted key settled with a screen change outside the idle
    /// mask.
    pub input_to_display: Option<bool>,
    /// Set only by the M4-C verifier (comparing runs), never by a run.
    pub calculation: Option<bool>,
}

#[derive(Debug, Default, Serialize)]
pub struct DisplayReport {
    pub view: Option<LcdView>,
    /// Why the framebuffer could not be read, if it could not.
    pub error: Option<String>,
    pub final_capture: Option<CaptureRecord>,
    pub script: Option<ScriptReport>,
    /// `--lcd-watch`: framebuffer stores and top writer PCs (whole run).
    pub fb_writes: Option<u64>,
    pub fb_writer_pcs: Vec<(u32, u64)>,
}

#[derive(Debug, Serialize)]
pub struct SegmentInfo {
    pub vaddr: u32,
    pub file_size: usize,
    pub mem_size: usize,
    pub flags: String,
}

#[derive(Debug, Serialize)]
pub struct UsedService {
    pub id: u32,
    pub name: Option<String>,
    pub status: String,
    pub calls: u64,
}

#[derive(Debug, Serialize)]
pub struct UnsupportedHit {
    pub id: u32,
    pub name: Option<String>,
    pub caller_pc: u32,
    pub calls: u64,
}

fn collect_unsupported_hits(trace: &TraceHub, registry: &Registry) -> Vec<UnsupportedHit> {
    trace
        .call_sites()
        .into_iter()
        .filter(|((id, _), _)| registry.handler(*id).is_none())
        .map(|((id, caller_pc), calls)| UnsupportedHit {
            id,
            name: names::service_name(id).map(str::to_owned),
            caller_pc,
            calls,
        })
        .collect()
}

#[derive(Debug, Serialize)]
pub struct FaultJson {
    pub kind: String,
    pub thread_id: u32,
    pub address: Option<u64>,
    pub pc: u32,
    pub regs: [u32; 16],
    pub cpsr: u32,
    pub last_pcs: Vec<u32>,
}

#[derive(Debug, Serialize)]
pub struct HeartbeatJson {
    pub service: String,
    pub caller_pc: u32,
    /// Caller's first two saved stack words at GetEvent time
    /// (diagnostic; see GuestArgs::stack_slots).
    pub stack_slots: [u32; 2],
    /// Thread that services the event loop.
    pub thread_id: u32,
    pub events_delivered: u32,
    /// SVC invocations of the event service from the pump site.
    pub pump_reentries: u64,
    pub instructions: u64,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Outcome {
    Heartbeat,
    LimitReached,
    UnsupportedStop,
    Fault,
    /// Every scripted key was delivered and settled.
    ScriptComplete,
    /// Runtime controller finished; its report carries the program outcome.
    ProgramComplete,
    /// A scripted key or the boot gate timed out.
    ScriptFailed,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Heartbeat => "heartbeat",
            Outcome::LimitReached => "limit-reached",
            Outcome::UnsupportedStop => "unsupported-service-stop",
            Outcome::Fault => "fault",
            Outcome::ScriptComplete => "script-complete",
            Outcome::ProgramComplete => "program-session-complete",
            Outcome::ScriptFailed => "script-failed",
        }
    }
}

/// The device thread's view of the key script's end.
struct DeviceThread {
    handle: std::thread::JoinHandle<Option<(ScriptReport, Option<Frame>)>>,
    result: Arc<std::sync::Mutex<Option<Tick>>>,
}

/// Runs the device-side event producers until the session stops: UI timer
/// events (reference cadence), the `--inject-key` probe, and the key
/// script. They only use the shared input queues and read guest memory.
fn spawn_device_thread(
    cfg: &RunConfig,
    mem: Arc<GuestMemory>,
    shared: Arc<SharedState>,
    trace: Arc<TraceHub>,
    session: Option<Arc<crate::session::LiveSession>>,
) -> DeviceThread {
    let result = Arc::new(std::sync::Mutex::new(None));
    let out = result.clone();
    let ui_timers = cfg.ui_timers;
    let inject_key = cfg.inject_key;
    let max_seconds = cfg.max_seconds;
    let started = Instant::now();
    let mut driver = cfg
        .program
        .is_none()
        .then(|| cfg.script.clone().map(ScriptDriver::new))
        .flatten();
    let mut program = cfg.program.clone().map(crate::runprog::Driver::new);
    let handle = std::thread::Builder::new()
        .name("device".into())
        .spawn(move || {
            let mut inject = Instant::now();
            let mut script_running = driver.is_some();
            while !shared.stopping() {
                // Deadlines must also wake an engine parked inside a host SVC.
                // Checking only after run_slice returns cannot bound an infinite
                // GetEvent/OSWaitForEvent with no producers.
                if started.elapsed().as_secs_f64() >= max_seconds {
                    trace.limit(format!(
                        "device wall-clock limit reached ({max_seconds:.1}s)"
                    ));
                    shared.set_stopping();
                    break;
                }
                if let Some(s) = &session {
                    s.tick(&mem, &shared, &trace);
                    s.capture(&mem, &shared);
                }
                shared.power_execution_allowed(false);
                if ui_timers && !shared.sleeping() {
                    // PrimU2's 60 Hz window timer raises SYS_TIMER every 11
                    // ticks and DEVICE_TIMER every 61.
                    let mut timers = shared.timers.lock().unwrap();
                    if shared.clock.now().saturating_sub(timers.system) >= SYS_TIMER_PERIOD {
                        shared.push_system_event(crate::services::UI_EVENT_TYPE_SYS_TIMER);
                        timers.system = shared.clock.now();
                    }
                    if shared.clock.now().saturating_sub(timers.device) >= DEVICE_TIMER_PERIOD {
                        shared.push_system_event(crate::services::UI_EVENT_TYPE_DEVICE_TIMER);
                        timers.device = shared.clock.now();
                    }
                }
                if let Some((key, interval_ms)) = inject_key {
                    if inject.elapsed() >= Duration::from_millis(interval_ms) {
                        shared.push_key_press(key);
                        inject = Instant::now();
                    }
                }
                if let Some(p) = program.as_mut() {
                    let t = p.tick(&mem, &shared, &trace);
                    trace.set_script_step(p.current_step());
                    if t != Tick::Continue {
                        *out.lock().unwrap() = Some(t);
                        shared.set_stopping();
                        break;
                    }
                }
                if script_running {
                    if let Some(d) = driver.as_mut() {
                        let t = d.tick(&mem, &shared);
                        trace.set_script_step(d.current_step());
                        if t != Tick::Continue {
                            script_running = false;
                            *out.lock().unwrap() = Some(t);
                        }
                    }
                }
                // The run loop is parked with the firmware in SysPowerOff;
                // end a sleeping run here once its script finished or its
                // time is up.
                if shared.sleeping()
                    && (!script_running && driver.is_some()
                        || started.elapsed().as_secs_f64() >= max_seconds)
                {
                    shared.set_stopping();
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            let mut evidence = program
                .and_then(|p| p.check_evidence())
                .or_else(|| driver.map(|d| (d.report().clone(), d.last_frame().cloned())));
            // A Check checkpoint is useful for blocked navigation, but is
            // not the program's final runtime framebuffer.
            if trace
                .runtime
                .as_ref()
                .is_some_and(|observer| !observer.snapshot().invocations.is_empty())
            {
                if let Some((_, frame)) = &mut evidence {
                    *frame = None;
                }
            }
            evidence
        })
        .expect("spawn device thread");
    DeviceThread { handle, result }
}

/// 11 and 61 ticks of a 60 Hz timer (PrimU2 LCD.cpp WM_TIMER).
const SYS_TIMER_PERIOD: Duration = Duration::from_micros(11 * 1_000_000 / 60);
const DEVICE_TIMER_PERIOD: Duration = Duration::from_micros(61 * 1_000_000 / 60);

pub struct RunSummary {
    pub report: RunReport,
    pub outcome: Outcome,
}

fn program_completion_evidence(runtime: Option<crate::runtime::RuntimeTrace>) -> String {
    match runtime {
        Some(runtime) => format!(
            "program controller stopped: {:?}: {}",
            runtime.terminal,
            runtime
                .reason
                .as_deref()
                .unwrap_or("no terminal reason recorded")
        ),
        None => "program controller stopped without runtime evidence".into(),
    }
}

#[cfg(test)]
mod evidence_tests {
    use super::*;

    #[test]
    fn stopped_program_reports_navigation_timeout_without_claiming_key_completion() {
        let runtime = crate::runtime::RuntimeTrace {
            terminal: Some(crate::runtime::ExecutionStatus::TimedOut),
            reason: Some("checking UI: key 1 not settled".into()),
            ..Default::default()
        };
        let evidence = program_completion_evidence(Some(runtime));
        assert!(evidence.contains("TimedOut"));
        assert!(evidence.contains("checking UI: key 1 not settled"));
        assert!(!evidence.contains("delivered and settled"));
    }
}

pub fn run(cfg: &RunConfig) -> Result<RunSummary, Box<dyn std::error::Error>> {
    run_with_session(cfg, None)
}

pub fn run_with_session(
    cfg: &RunConfig,
    session: Option<Arc<crate::session::LiveSession>>,
) -> Result<RunSummary, Box<dyn std::error::Error>> {
    let trace = Arc::new(TraceHub::new(cfg.trace.clone())?);
    // Before the firmware touches anything (`--storage-diff`).
    let storage_before = cfg
        .storage_diff
        .then(|| crate::storage::snapshot(&cfg.data_dir));

    // ── Stage 1: firmware load ────────────────────────────────────────
    trace.stage("load", format!("firmware {}", cfg.firmware_path.display()));
    let elf = ElfImage::load(&cfg.firmware_path)?;
    let hash = sha256_file(&cfg.firmware_path);
    if (cfg.trace.compiler || cfg.trace.runtime)
        && hash.as_deref() != Some(crate::compiler::FIRMWARE_SHA256)
    {
        return Err("unsupported firmware for compiler observation".into());
    }
    trace.stage(
        "load",
        format!(
            "ELF32 ARM ok: entry {:#010X}, {} PT_LOAD segment(s), {} bytes",
            elf.entry,
            elf.segments.len(),
            elf.file_size
        ),
    );

    let World {
        mem,
        shared,
        trace,
        sp,
        workers,
        mut cpu,
        segments: seg_infos,
        registry,
    } = if cfg.resume_live {
        let session = session
            .as_ref()
            .ok_or("Live restore requires a session owner")?;
        restore::prepare(cfg, session)?
    } else {
        boot_world(cfg, &elf, trace)?
    };

    let start = Instant::now();
    let mut heartbeat_events: Option<HeartbeatJson> = None;
    let outcome: Outcome;
    let evidence: String;
    let mut fault_json: Option<FaultJson> = None;
    // Device-side producers (UI timers, key injection, key script) run on
    // their own host thread: the main guest thread blocks in long
    // OSWaitForEvent calls that only the UI pump ends, and the pump only
    // runs when GetEvent has something to deliver.
    let device = spawn_device_thread(
        cfg,
        mem.clone(),
        shared.clone(),
        trace.clone(),
        session.clone(),
    );

    let get_event_id = names::service_id_by_name("GetEvent").unwrap();

    loop {
        // Deliver virtual IRQ ticks between slices (deterministic order).
        {
            let mut timers = shared.timers.lock().unwrap();
            if !shared.sleeping()
                && shared.clock.now().saturating_sub(timers.irq)
                    >= Duration::from_millis(cfg.irq_tick_ms)
            {
                timers.irq = shared.clock.now();
                drop(timers);
                shared.queue_due_isrs();
            }
        }
        cpu.dispatch_pending_isrs();
        match cpu.run_slice(cfg.slice_instructions)? {
            crate::engine::RunSliceOutcome::Progress => {}
            crate::engine::RunSliceOutcome::Stopped(reason) => {
                match reason {
                    StopReason::UnsupportedService { id, caller_pc } => {
                        outcome = Outcome::UnsupportedStop;
                        evidence = format!(
                            "strict policy stopped at unimplemented service {id:#07X} ({}) called from {caller_pc:#010X}",
                            registry.name(id).unwrap_or("unknown"),
                        );
                    }
                    StopReason::Fault => {
                        outcome = Outcome::Fault;
                        if let Some(f) = cpu.fault_report() {
                            evidence = f.describe();
                            tracing::error!(target: "prime_emulator::fault", "guest fault: {evidence}");
                            fault_json = Some(f.to_json());
                        } else {
                            evidence = "guest fault (no report)".into();
                        }
                    }
                    StopReason::Requested if start.elapsed().as_secs_f64() >= cfg.max_seconds => {
                        outcome = Outcome::LimitReached;
                        evidence = format!("time limit reached ({:.1}s)", cfg.max_seconds);
                    }
                    StopReason::Requested if cfg.program.is_some() => {
                        outcome = Outcome::ProgramComplete;
                        evidence = "program controller requested shutdown".into();
                    }
                    other => {
                        evidence = format!("stopped: {other:?}");
                        outcome = Outcome::LimitReached;
                    }
                }
                break;
            }
        }

        if let Some(s) = &session {
            s.capture(&mem, &shared);
        }

        // Heartbeat probe: count GetEvent calls that returned with a real
        // batch. The handler bumps the total; we require the guest to have
        // re-entered it from the same loop, which call-site counters show.
        let delivered = shared.input_delivered();
        if delivered >= cfg.heartbeat_min_events
            && cpu.instructions >= cfg.heartbeat_min_instructions
        {
            let sites = trace.call_sites();
            let getev = sites
                .iter()
                .filter(|((id, _), _)| *id == get_event_id)
                .max_by_key(|(_, c)| *c);
            let chain = shared.getevent_chain();
            if let Some(((_, caller_pc), calls)) = getev {
                if *calls >= cfg.heartbeat_min_events as u64 && heartbeat_events.is_none() {
                    trace.heartbeat(format!(
                        "firmware event loop verified: GetEvent serviced {delivered} injected key events, re-entered from caller {caller_pc:#010X} {calls} times, no faults"
                    ));
                    heartbeat_events = Some(HeartbeatJson {
                        service: "GetEvent".into(),
                        caller_pc: *caller_pc,
                        stack_slots: [chain[1], chain[2]],
                        thread_id: shared.input_thread(),
                        events_delivered: delivered,
                        pump_reentries: *calls,
                        instructions: cpu.instructions,
                    });
                    if cfg.script.is_none() && cfg.program.is_none() && session.is_none() {
                        outcome = Outcome::Heartbeat;
                        evidence = format!(
                            "firmware event loop verified: GetEvent serviced {delivered} injected key events, re-entered from caller {caller_pc:#010X} {calls} times, no faults"
                        );
                        break;
                    }
                }
            }
        }

        // Scripted input (M4) finished on the device thread?
        let finished = device.result.lock().unwrap().take();
        match finished {
            None | Some(Tick::Continue) => {}
            Some(Tick::Done) => {
                outcome = if cfg.program.is_some() {
                    Outcome::ProgramComplete
                } else {
                    Outcome::ScriptComplete
                };
                evidence = if cfg.program.is_some() {
                    program_completion_evidence(trace.runtime.as_ref().map(|o| o.snapshot()))
                } else {
                    format!(
                        "key script completed: {} item(s) delivered and settled",
                        cfg.script.as_ref().map_or(0, |s| s.keys.len())
                    )
                };
                break;
            }
            Some(Tick::Failed(m)) => {
                outcome = Outcome::ScriptFailed;
                evidence = format!("key script failed: {m}");
                break;
            }
        }

        if shared.thread_is_exiting() {
            outcome = Outcome::LimitReached;
            evidence = "main guest thread called OSExitThread".to_owned();
            break;
        }
        if cpu.instructions >= cfg.max_instructions {
            outcome = Outcome::LimitReached;
            evidence = format!("instruction limit reached ({})", cfg.max_instructions);
            break;
        }
        let elapsed = start.elapsed().as_secs_f64();
        if elapsed >= cfg.max_seconds {
            outcome = Outcome::LimitReached;
            evidence = format!("time limit reached ({:.1}s)", cfg.max_seconds);
            break;
        }
    }

    shared.set_stopping();
    let _ = cpu.take_stop_reason();
    let script = device.handle.join().unwrap_or(None);
    workers.shutdown();
    let (outcome, evidence) = if let Some(failure) = shared.take_thread_failure() {
        let outcome = if matches!(failure.reason, StopReason::UnsupportedService { .. }) {
            Outcome::UnsupportedStop
        } else {
            Outcome::Fault
        };
        fault_json = failure.fault.map(|f| f.to_json());
        (
            outcome,
            format!("guest thread {} failed: {}", failure.tid, failure.detail),
        )
    } else {
        (outcome, evidence)
    };
    let evidence = if cfg.program.is_some() && outcome == Outcome::ProgramComplete {
        program_completion_evidence(trace.runtime.as_ref().map(|o| o.snapshot()))
    } else {
        evidence
    };

    // ── Report ────────────────────────────────────────────────────────
    let svc_calls_total: u64 = trace.svc_totals().iter().map(|(_, c)| *c).sum();
    let used_services = registry
        .used_services()
        .into_iter()
        .map(|(id, name, status, calls)| UsedService {
            id,
            name: name.map(str::to_owned),
            status: status.to_owned(),
            calls,
        })
        .collect();
    let unsupported_hits = collect_unsupported_hits(&trace, &registry);

    trace.stage("done", format!("outcome: {}", outcome.as_str()));
    let threads = {
        let mut t: Vec<ThreadInfo> = shared
            .thread_instructions
            .lock()
            .unwrap()
            .iter()
            .map(|(&tid, &n)| ThreadInfo {
                tid,
                instructions: n,
            })
            .collect();
        t.push(ThreadInfo {
            tid: 0,
            instructions: cpu.instructions,
        });
        t.sort_by_key(|t| t.tid);
        t
    };
    let top_call_sites = trace
        .call_sites()
        .into_iter()
        .take(20)
        .map(|((id, caller_pc), calls)| CallSiteInfo {
            id,
            name: names::service_name(id).map(str::to_owned),
            caller_pc,
            calls,
        })
        .collect();
    let display = display_report(cfg, &mem, &shared, script.as_ref());
    let (fs_events, fs_events_dropped) = trace.fs_log();
    let script_report = display.script.as_ref();
    let outcomes = Outcomes {
        firmware_execution: !matches!(outcome, Outcome::Fault | Outcome::UnsupportedStop)
            && cpu.instructions > 0,
        framebuffer_capture: (cfg.script.is_some() || cfg.screenshot.is_some())
            .then(|| display.final_capture.is_some()),
        input_delivery: script_report.map(|s| {
            s.keys.len() == cfg.script.as_ref().map_or(0, |c| c.keys.len())
                && s.keys.iter().all(|k| k.delivered_ms.is_some())
        }),
        // Every real input changed the screen lastingly; IDLE controls must
        // not have.
        input_to_display: script_report.map(|s| {
            s.keys.len() == cfg.script.as_ref().map_or(0, |c| c.keys.len())
                && s.keys.iter().all(|k| {
                    let idle = k.code == 0 && k.name == "IDLE";
                    (k.stable_change.changed > 0) != idle
                })
        }),
        calculation: None,
    };
    let report = RunReport {
        firmware: cfg.firmware_path.display().to_string(),
        firmware_sha256: hash,
        entry: elf.entry,
        segments: seg_infos,
        initial_sp: sp,
        outcome: outcome.as_str().to_owned(),
        evidence: evidence.clone(),
        instructions: cpu.instructions,
        elapsed_secs: start.elapsed().as_secs_f64(),
        last_pc: cpu.pc(),
        svc_calls_total,
        used_services,
        unsupported_hits,
        fault: fault_json,
        heartbeat: heartbeat_events,
        threads,
        irq_delivered: shared.irq_delivery_counts(),
        top_call_sites,
        outcomes,
        display,
        storage: storage_before
            .as_ref()
            .map(|b| crate::storage::diff(b, &crate::storage::snapshot(&cfg.data_dir))),
        fs_events,
        fs_events_dropped,
        compiler: trace.compiler.as_ref().map(|o| o.snapshot()),
        runtime: trace.runtime.as_ref().map(|o| o.snapshot()),
    };
    Ok(RunSummary { report, outcome })
}

/// Owns all guest workers for this run. The spawner keeps only a Weak state
/// reference, and creation/registration is serialized with the shutdown drain.
struct GuestWorkers {
    shared: Arc<SharedState>,
}
impl GuestWorkers {
    fn install(
        mem: &Arc<GuestMemory>,
        registry: &Arc<Registry>,
        shared: &Arc<SharedState>,
        trace: &Arc<TraceHub>,
        policy: UnsupportedPolicy,
        slice: usize,
    ) -> Self {
        let weak = Arc::downgrade(shared);
        let mem = mem.clone();
        let registry = registry.clone();
        let trace = trace.clone();
        shared.set_thread_spawner(Arc::new(move |tid, func, arg, stack_size| {
            let Some(shared) = weak.upgrade() else {
                return;
            };
            // Lock until the worker has been registered: shutdown cannot miss
            // an in-flight creation, and no new thread starts after stopping.
            let mut handles = shared.thread_handles.lock().unwrap();
            if shared.stopping() {
                return;
            }
            let memory = mem.clone();
            let registry = registry.clone();
            let trace = trace.clone();
            let state = shared.clone();
            let spawned = std::thread::Builder::new()
                .name(format!("prime-guest-{tid}"))
                .spawn(move || {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        run_guest_worker(
                            memory, registry, &state, trace, policy, tid, func, arg, stack_size,
                            slice,
                        )
                    }));
                    match result {
                        Ok(Ok(())) => {}
                        Ok(Err(failure)) => state.note_thread_failure(failure),
                        Err(panic) => state.note_thread_failure(crate::services::ThreadFailure {
                            tid,
                            reason: StopReason::Fault,
                            fault: None,
                            detail: format!(
                                "host worker panicked: {}",
                                ppl_diag::crash::describe_caught(&*panic)
                            ),
                        }),
                    }
                });
            match spawned {
                Ok(handle) => {
                    handles.insert(tid, handle);
                }
                Err(e) => shared.note_thread_failure(crate::services::ThreadFailure {
                    tid,
                    reason: StopReason::Fault,
                    fault: None,
                    detail: format!("cannot spawn host worker: {e}"),
                }),
            }
        }));
        Self {
            shared: shared.clone(),
        }
    }
    fn shutdown(&self) {
        self.shared.set_stopping();
        self.shared.thread_spawner.lock().unwrap().take();
        let handles = std::mem::take(&mut *self.shared.thread_handles.lock().unwrap());
        // No table/sync lock is held while a worker unwinds its SVC wait.
        for (tid, handle) in handles {
            if handle.join().is_err() {
                self.shared
                    .note_thread_failure(crate::services::ThreadFailure {
                        tid,
                        reason: StopReason::Fault,
                        fault: None,
                        detail: "host worker panicked".into(),
                    });
            }
        }
    }
}
impl Drop for GuestWorkers {
    fn drop(&mut self) {
        self.shutdown();
    }
}
struct GuestStack {
    mem: Arc<GuestMemory>,
    address: u32,
    shared: std::sync::Weak<SharedState>,
    tid: u32,
}
impl Drop for GuestStack {
    fn drop(&mut self) {
        let _gate = self.mem.snapshot_gate.enter();
        if let Some(shared) = self.shared.upgrade() {
            shared.thread_stacks.lock().unwrap().remove(&self.tid);
            shared.finish_guest_thread(self.tid);
        }
        self.mem.heap_free(self.address);
    }
}

#[allow(clippy::too_many_arguments)]
fn run_guest_worker(
    mem: Arc<GuestMemory>,
    registry: Arc<Registry>,
    shared: &Arc<SharedState>,
    trace: Arc<TraceHub>,
    policy: UnsupportedPolicy,
    tid: u32,
    func: u32,
    arg: u32,
    stack_size: usize,
    slice: usize,
) -> Result<(), crate::services::ThreadFailure> {
    let fail = |detail: String| {
        shared.set_stopping();
        crate::services::ThreadFailure {
            tid,
            reason: StopReason::Fault,
            fault: None,
            detail,
        }
    };
    // Construction writes the shared allocator before this owner can publish
    // its first CPU boundary. It must obey the same exclusion as execution.
    let owner = shared.safe_points.register(tid);
    let startup_memory = mem.clone();
    let startup = startup_memory.snapshot_gate.enter();
    let address = mem
        .heap_alloc(stack_size)
        .map_err(|e| fail(e.to_string()))?;
    let _stack = GuestStack {
        mem: mem.clone(),
        address,
        shared: Arc::downgrade(shared),
        tid,
    };
    shared.thread_stacks.lock().unwrap().insert(tid, address);
    let mut cpu = CpuThread::new_owned(
        mem,
        registry,
        shared.clone(),
        trace.clone(),
        policy,
        owner,
        Vec::new(),
    )
    .map_err(|e| fail(format!("engine creation: {e}")))?;
    cpu.set_entry(func, address + stack_size as u32, arg)
        .map_err(|e| fail(format!("entry setup: {e}")))?;
    drop(startup);
    trace.thread_event(format!("thread {tid} running: pc {func:#010X}"));
    drive_guest_worker(&mut cpu, shared, &trace, tid, slice)
}
fn drive_guest_worker(
    cpu: &mut CpuThread,
    shared: &Arc<SharedState>,
    trace: &TraceHub,
    tid: u32,
    slice: usize,
) -> Result<(), crate::services::ThreadFailure> {
    let fail = |detail: String| {
        shared.set_stopping();
        crate::services::ThreadFailure {
            tid,
            reason: StopReason::Fault,
            fault: None,
            detail,
        }
    };

    while !shared.stopping() && !shared.thread_is_exiting() {
        match cpu.run_slice(slice) {
            Ok(crate::engine::RunSliceOutcome::Progress) => {
                shared.note_thread_instructions(tid, cpu.instructions);
            }
            Ok(crate::engine::RunSliceOutcome::Stopped(reason)) => {
                if matches!(
                    reason,
                    StopReason::Fault | StopReason::UnsupportedService { .. }
                ) {
                    shared.set_stopping();
                    return Err(crate::services::ThreadFailure {
                        tid,
                        reason,
                        fault: cpu.fault_report().map(Box::new),
                        detail: format!("{reason:?} at pc {:#010X}", cpu.pc()),
                    });
                }
                break;
            }
            Err(e) => return Err(fail(format!("engine error: {e}"))),
        }
    }
    shared.note_thread_instructions(tid, cpu.instructions);
    trace.thread_event(format!(
        "thread {tid} finished: {} instructions, pc {:#010X}",
        cpu.instructions,
        cpu.pc()
    ));
    Ok(())
}

struct World {
    registry: Arc<Registry>,
    mem: Arc<GuestMemory>,
    shared: Arc<SharedState>,
    trace: Arc<TraceHub>,
    sp: u32,
    workers: GuestWorkers,
    cpu: CpuThread,
    segments: Vec<SegmentInfo>,
}
fn boot_world(
    cfg: &RunConfig,
    elf: &ElfImage,
    trace: Arc<TraceHub>,
) -> Result<World, Box<dyn std::error::Error>> {
    // ── Stage 2: guest memory ────────────────────────────────────────
    let mut mem = GuestMemory::new();
    // Null/trap page (ref maps 0x0 with 16 bytes; page granularity here).
    mem.map("null", regions::NULL_PAGE, regions::NULL_PAGE_SIZE)?;
    // Dynamic heap, pre-mapped (ref: 0x20000000, 256 MiB).
    mem.map("heap", regions::HEAP, regions::HEAP_SIZE)?;
    let heap_budget = cfg.heap_budget_bytes.unwrap_or(regions::HEAP_SIZE);
    if heap_budget == 0 || heap_budget > regions::HEAP_SIZE || heap_budget % 4096 != 0 {
        return Err("heap allocation budget must be page-aligned and within 1..=256 MiB".into());
    }
    mem.set_heap(regions::HEAP, heap_budget);
    trace.stage(
        "memory-budget",
        format!(
            "mapped={} allocation_budget={heap_budget}; budget is not total physical G1 RAM",
            regions::HEAP_SIZE
        ),
    );
    // Kernel ROM: inert data (ref maps PRIME_OS.ROM at 0x30000000 RWX and
    // never enters it).
    mem.map("os-rom", regions::OS_ROM, regions::OS_ROM_MAX)?;
    if let Some(rom_path) = &cfg.os_rom_path {
        match OsRom::load(rom_path) {
            Ok(rom) => {
                if rom.load_addr != regions::OS_ROM {
                    trace.info(format!(
                        "OS ROM header load address {:#010X} differs from reference map {:#010X}; using reference map",
                        rom.load_addr, regions::OS_ROM
                    ));
                }
                let n = rom.bytes.len().min(regions::OS_ROM_MAX);
                mem.write_bytes(regions::OS_ROM, &rom.bytes[..n])?;
                trace.stage(
                    "load",
                    format!("OS ROM mapped inert: {n} bytes, entry {:#010X}", rom.entry),
                );
            }
            Err(e) => {
                trace.info(format!("OS ROM ignored: {e}"));
            }
        }
    } else {
        trace.info("no OS ROM supplied; 0x30000000 mapped zeroed (inert, reference behavior)");
    }
    // Exception/vector page (ref maps 0x31FFF000).
    mem.map(
        "exception-page",
        regions::EXCEPTION_PAGE,
        regions::EXCEPTION_PAGE_SIZE,
    )?;
    // Firmware segments.
    let mut seg_infos = Vec::new();
    for (i, seg) in elf.segments.iter().enumerate() {
        let mut flags = String::new();
        if seg.readable {
            flags.push('r');
        }
        if seg.writable {
            flags.push('w');
        }
        if seg.executable {
            flags.push('x');
        }
        mem.map(mem::block_name(i), seg.vaddr, seg.mem_size)?;
        mem.write_bytes(seg.vaddr, elf.segment_bytes(seg))?;
        trace.map(&format!("elf-seg-{i}"), seg.vaddr, seg.mem_size);
        seg_infos.push(SegmentInfo {
            vaddr: seg.vaddr,
            file_size: seg.file_size,
            mem_size: seg.mem_size,
            flags,
        });
    }
    // Pre-map platform DLLs at their preferred image bases so fixed-base
    // WinCE images (no .reloc) load exactly where the firmware expects.
    {
        let sys_dir = cfg.data_dir.join("A/WINDOW/SYSTEM");
        let mut entries: Vec<_> = std::fs::read_dir(&sys_dir)
            .into_iter()
            .flatten()
            .flatten()
            .collect();
        entries.sort_by_key(|e| e.file_name());
        let probes: Vec<(String, pe::PeProbe)> = entries
            .iter()
            .filter(|e| {
                e.path()
                    .extension()
                    .and_then(|x| x.to_str())
                    .is_some_and(|x| x.eq_ignore_ascii_case("dll"))
            })
            .filter_map(|e| {
                let bytes = std::fs::read(e.path()).ok()?;
                let probe = pe::probe_headers(&bytes).ok()?;
                Some((e.file_name().to_string_lossy().to_uppercase(), probe))
            })
            .collect();
        for i in pe::premap_plan(&probes) {
            let (name, p) = &probes[i];
            let size = crate::memory::page_round(p.size_of_image as usize);
            if mem.covering_block(p.image_base, size).is_none()
                && mem.map("pe-prefixed", p.image_base, size).is_ok()
            {
                trace.map(&format!("pe-{name}"), p.image_base, size);
            }
        }
    }

    // LCD register block (ref maps 0x4C800000..0x4E000000).
    mem.map("lcd-regs", regions::LCD_REGS, regions::LCD_REGS_SIZE)?;
    // S3C2416 PWM timer block (ref maps 0x51000000, 0x44 bytes used).
    mem.map("pwm-timers", regions::PWM_TIMERS, regions::PWM_TIMERS_SIZE)?;
    // RTC block (ref maps 0x57000000, 0x100).
    mem.map("rtc", regions::RTC, regions::RTC_SIZE)?;

    let mem = Arc::new(mem);

    // ── Stage 3: services ────────────────────────────────────────────
    let mut registry = Registry::new();
    handlers::install(&mut registry);
    let registry = Arc::new(registry);
    let shared = Arc::new(SharedState::new(
        cfg.data_dir.clone(),
        cfg.firmware_guest_path.clone(),
    ));
    // Must be set before any engine is built (engines install the hook).
    shared
        .lcd_watch
        .enabled
        .store(cfg.lcd_watch, std::sync::atomic::Ordering::Relaxed);

    // Main thread stack: heap-allocated like the reference (top of block).
    let stack_va = mem.heap_alloc(MAIN_STACK_SIZE)?;
    let sp = stack_va + MAIN_STACK_SIZE as u32;
    trace.stage(
        "cpu",
        format!(
            "main thread: entry {:#010X}, sp {:#010X} (stack at {:#010X})",
            elf.entry, sp, stack_va
        ),
    );

    // Virtual IRQ delivery: pending ticks are delivered synchronously
    // between main-thread slices by executing the registered guest ISR on
    // the main engine with full register save/restore. This matches real
    // hardware far better than a concurrent ISR engine, whose writes raced
    // the running main thread (observed as torn callback pointers during
    // M2 diagnosis).
    let workers = GuestWorkers::install(
        &mem,
        &registry,
        &shared,
        &trace,
        cfg.on_unsupported,
        cfg.slice_instructions.min(10_000),
    );

    // ── Stage 4: execution ───────────────────────────────────────────
    let mut cpu = CpuThread::new(
        mem.clone(),
        registry.clone(),
        shared.clone(),
        trace.clone(),
        cfg.on_unsupported,
        0,
        cfg.watches.clone(),
    )?;
    cpu.set_entry(elf.entry, sp, 0)?;
    crate::services::usb::install_worker(&mem, &shared)?;
    trace.stage("cpu", "starting execution (ARM state at ELF entry)");

    Ok(World {
        registry,
        mem,
        shared,
        trace,
        sp,
        workers,
        cpu,
        segments: seg_infos,
    })
}

/// Final framebuffer capture (and screenshot), plus script evidence.
fn display_report(
    cfg: &RunConfig,
    mem: &GuestMemory,
    shared: &SharedState,
    script: Option<&(ScriptReport, Option<Frame>)>,
) -> DisplayReport {
    let mut out = DisplayReport {
        script: script.map(|(report, _)| report.clone()),
        ..DisplayReport::default()
    };
    if cfg.lcd_watch {
        out.fb_writes = Some(shared.lcd_watch.writes());
        out.fb_writer_pcs = shared.lcd_watch.top_pcs(16);
    }
    if cfg.script.is_none() && cfg.screenshot.is_none() {
        return out;
    }
    let lcd = *shared.lcd_object.lock().unwrap();
    let view = match LcdView::locate(mem, lcd) {
        Ok(v) => v,
        Err(e) => {
            out.error = Some(e.to_string());
            return out;
        }
    };
    out.view = Some(view);
    // Prefer the script driver's last settled frame: it is the last guest
    // state the settlement gate verified. A fresh read here can catch the
    // firmware's idle history repaint mid-flight (M4 observed a partially
    // clipped entry when the run stopped between the settled capture and
    // this read).
    let frame = match script.and_then(|(_, frame)| frame.as_ref()) {
        Some(f) => f.clone(),
        None => match view.capture(mem) {
            Ok(f) => f,
            Err(e) => {
                out.error = Some(e.to_string());
                return out;
            }
        },
    };
    let png = cfg
        .screenshot
        .as_ref()
        .and_then(|p| match frame.save_png(p) {
            Ok(()) => Some(p.display().to_string()),
            Err(e) => {
                out.error = Some(format!("screenshot not written: {e}"));
                None
            }
        });
    out.final_capture = Some(CaptureRecord {
        checkpoint: "final".into(),
        elapsed_ms: 0,
        sha256: frame.sha256(),
        unique_colors: frame.unique_colors(),
        changed_vs_previous: script
            .and_then(|(_, frame)| frame.as_ref())
            .map(|prev| frame.diff(prev, None)),
        png,
    });
    out
}

mod mem {
    pub fn block_name(i: usize) -> &'static str {
        match i {
            0 => "elf-seg-0",
            1 => "elf-seg-1",
            2 => "elf-seg-2",
            _ => "elf-seg",
        }
    }
}

impl FaultReport {
    /// `<kind> at pc=…`, then the fault address and thread, the registers,
    /// and the PCs executed last (oldest first) when code tracing was on.
    pub fn describe(&self) -> String {
        use std::fmt::Write as _;
        let mut text = format!("{} at pc={:#010X}", self.kind, self.pc);
        if let Some(addr) = self.addr {
            let _ = write!(text, " address={addr:#010X}");
        }
        let _ = write!(text, " thread={}", self.thread_id);
        let names = [
            "r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12", "sp",
            "lr", "pc",
        ];
        text.push_str("\nregisters:");
        for (name, value) in names.iter().zip(self.regs) {
            let _ = write!(text, " {name}={value:#010X}");
        }
        let _ = write!(text, " cpsr={:#010X}", self.cpsr);
        if self.last_pcs.is_empty() {
            text.push_str("\nlast PCs: not recorded (set PRIME_SESSION_TRACE_CODE=1 in a session, or --trace-code)");
        } else {
            let shown = &self.last_pcs[self.last_pcs.len().saturating_sub(16)..];
            text.push_str("\nlast PCs:");
            for pc in shown {
                let _ = write!(text, " {pc:#010X}");
            }
        }
        text
    }
    pub fn to_json(&self) -> FaultJson {
        FaultJson {
            kind: self.kind.clone(),
            thread_id: self.thread_id,
            address: self.addr,
            pc: self.pc,
            regs: self.regs,
            cpsr: self.cpsr,
            last_pcs: self.last_pcs.clone(),
        }
    }
}

fn sha256_file(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(hasher.finalize_hex())
}

#[cfg(test)]
mod worker_tests {
    use super::*;
    fn setup() -> (
        Arc<GuestMemory>,
        Arc<Registry>,
        Arc<SharedState>,
        Arc<TraceHub>,
    ) {
        let mut mem = GuestMemory::new();
        mem.map("code", 0x1000_0000, 4096).unwrap();
        mem.map("heap", 0x2000_0000, 0x10000).unwrap();
        mem.set_heap(0x2000_0000, 0x10000);
        let mut registry = Registry::new();
        handlers::install(&mut registry);
        (
            Arc::new(mem),
            Arc::new(registry),
            Arc::new(SharedState::new(PathBuf::new(), "A:/test".into())),
            Arc::new(TraceHub::new(TraceConfig::default()).unwrap()),
        )
    }
    #[test]
    fn wall_clock_deadline_wakes_a_host_wait_without_input_or_timers() {
        let (mem, _, shared, trace) = setup();
        let cfg = RunConfig {
            max_seconds: 0.025,
            ui_timers: false,
            ..Default::default()
        };
        let device = spawn_device_thread(&cfg, mem, shared.clone(), trace, None);
        let event = crate::services::sync::HostEvent::new(false, false);
        let started = Instant::now();
        assert!(!event.wait(u32::MAX, &|| shared.stopping()));
        assert!(shared.stopping());
        assert!(started.elapsed() < ppl_diag::testing::scaled(Duration::from_secs(2)));
        device.handle.join().unwrap();
    }

    fn wait_finished(shared: &SharedState, tid: u32) {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if shared
                .thread_handles
                .lock()
                .unwrap()
                .get(&tid)
                .is_some_and(|h| h.is_finished())
            {
                return;
            }
            assert!(Instant::now() < deadline, "guest worker did not finish");
            std::thread::yield_now();
        }
    }
    #[test]
    fn worker_exit_reclaims_stack_joins_and_does_not_keep_run_alive() {
        let (mem, registry, shared, trace) = setup();
        let id = names::service_id_by_name("OSExitThread").unwrap();
        let code: Vec<u8> = [0xe92d0001u32, 0xe92d4000, 0xef000000 | id, 0xeafffffe]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        mem.write_bytes(0x1000_0000, &code).unwrap();
        let weak = Arc::downgrade(&shared);
        let workers = GuestWorkers::install(
            &mem,
            &registry,
            &shared,
            &trace,
            UnsupportedPolicy::Stop,
            100,
        );
        shared.spawn_thread(1, 0x1000_0000, 0, 4096);
        wait_finished(&shared, 1);
        workers.shutdown();
        assert!(shared.thread_handles.lock().unwrap().is_empty());
        assert_eq!(mem.heap_allocated(), 0, "finished stack was leaked");
        assert!(shared.take_thread_failure().is_none());
        drop(workers);
        drop(shared);
        assert!(weak.upgrade().is_none(), "spawner retained SharedState");
    }
    #[test]
    fn a_queued_worker_cannot_allocate_or_publish_a_stack_inside_a_memory_capture() {
        let (mem, registry, shared, trace) = setup();
        let id = names::service_id_by_name("OSExitThread").unwrap();
        let code: Vec<u8> = [0xe92d0001u32, 0xe92d4000, 0xef000000 | id, 0xeafffffe]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        mem.write_bytes(0x10000000, &code).unwrap();
        let workers = GuestWorkers::install(
            &mem,
            &registry,
            &shared,
            &trace,
            UnsupportedPolicy::Stop,
            100,
        );
        let before = mem.heap_stats();
        let capture = mem.snapshot_gate.try_snapshot().unwrap();
        let tid = shared.alloc_thread_id();
        shared
            .create_guest_thread(
                tid,
                crate::services::ThreadRecord {
                    entry: 0x10000000,
                    arg: 0,
                    stack_size: 4096,
                },
                false,
            )
            .unwrap();
        let end = Instant::now() + Duration::from_secs(3);
        while mem.snapshot_gate.entries_waiting() == 0 {
            assert!(
                Instant::now() < end,
                "Worker did not reach memory exclusion"
            );
            std::thread::yield_now();
        }
        assert_eq!(
            mem.heap_stats(),
            before,
            "A newly queued host worker changed the captured allocator before owner admission"
        );
        assert!(shared.thread_stacks.lock().unwrap().is_empty());
        drop(capture);
        wait_finished(&shared, tid);
        workers.shutdown();
        assert_eq!(mem.heap_stats().0, before.0);
    }
    #[test]
    fn restored_queued_worker_runs_once_and_finished_workers_are_not_relaunched() {
        use crate::{memory::image::MemoryImage, services::image::KernelImage};
        let (mem, registry, _, trace) = setup();
        let data = tempfile::tempdir().unwrap();
        std::fs::create_dir(data.path().join("C")).unwrap();
        let shared = Arc::new(SharedState::new(data.path().into(), "A:/test".into()));
        let exit = names::service_id_by_name("OSExitThread").unwrap();
        let code: Vec<u8> = [
            0xe5901000u32,
            0xe2811001,
            0xe5801000,
            0xe92d0001,
            0xe92d4000,
            0xef000000 | exit,
            0xeafffffe,
        ]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
        mem.write_bytes(0x10000000, &code).unwrap();
        let workers = GuestWorkers::install(
            &mem,
            &registry,
            &shared,
            &trace,
            UnsupportedPolicy::Stop,
            100,
        );
        let pause = shared.safe_points.pause(Duration::from_secs(3)).unwrap();
        let capture = mem.snapshot_gate.try_snapshot().unwrap();
        let tid = shared.alloc_thread_id();
        shared
            .create_guest_thread(
                tid,
                crate::services::ThreadRecord {
                    entry: 0x10000000,
                    arg: 0x10000800,
                    stack_size: 4096,
                },
                false,
            )
            .unwrap();
        let end = Instant::now() + Duration::from_secs(3);
        while !shared.safe_points.registrations_waiting().contains(&tid) {
            assert!(Instant::now() < end);
            std::thread::yield_now();
        }
        let image =
            KernelImage::capture_while_guarded(&shared, &mem, &pause, &capture, "worker-roundtrip")
                .unwrap();
        let bytes = image.to_bytes().unwrap();
        let ram = MemoryImage::capture_while_guarded(&mem, &capture, "worker-roundtrip").unwrap();
        drop(pause);
        drop(capture);
        wait_finished(&shared, tid);
        workers.shutdown();
        assert_eq!(mem.read_u32(0x10000800).unwrap(), 1);

        let restored_memory = Arc::new(ram.restore("worker-roundtrip").unwrap());
        let restored = KernelImage::from_bytes(&bytes)
            .unwrap()
            .restore(
                restored_memory.clone(),
                data.path().into(),
                "worker-roundtrip",
            )
            .unwrap();
        assert_eq!(restored.pending_starts.len(), 1);
        assert_eq!(restored.pending_starts[0].0, tid);
        assert!(restored.owners.is_empty());
        let restored_shared = Arc::new(restored.shared);
        let restored_trace = Arc::new(TraceHub::new(TraceConfig::default()).unwrap());
        let restored_workers = GuestWorkers::install(
            &restored_memory,
            &registry,
            &restored_shared,
            &restored_trace,
            UnsupportedPolicy::Stop,
            100,
        );
        drop(restored.startup);
        for (id, record) in restored.pending_starts {
            restored_shared.spawn_thread(id, record.entry, record.arg, record.stack_size);
        }
        wait_finished(&restored_shared, tid);
        assert_eq!(restored_memory.read_u32(0x10000800).unwrap(), 1);
        assert_eq!(restored_memory.heap_stats().0, 0);

        let pause = restored_shared
            .safe_points
            .pause(Duration::from_secs(3))
            .unwrap();
        let finished = KernelImage::capture(
            &restored_shared,
            &restored_memory,
            &pause,
            "worker-roundtrip",
        )
        .unwrap();
        let ram = MemoryImage::capture(&restored_memory, "worker-roundtrip").unwrap();
        drop(pause);
        let again = finished
            .restore(
                Arc::new(ram.restore("worker-roundtrip").unwrap()),
                data.path().into(),
                "worker-roundtrip",
            )
            .unwrap();
        assert!(
            again.pending_starts.is_empty(),
            "A completed worker cannot become a fresh launch after restore"
        );
        assert!(again.owners.is_empty());
        restored_workers.shutdown();
    }
    #[test]
    fn child_fault_stops_run_without_runtime_observation() {
        let (mem, registry, shared, trace) = setup();
        let code: Vec<u8> = [0xe3a01000u32, 0xe5912000, 0xeafffffe]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        mem.write_bytes(0x1000_0000, &code).unwrap();
        let workers = GuestWorkers::install(
            &mem,
            &registry,
            &shared,
            &trace,
            UnsupportedPolicy::Stop,
            100,
        );
        shared.spawn_thread(7, 0x1000_0000, 123, 4096);
        wait_finished(&shared, 7);
        workers.shutdown();
        let failure = shared.take_thread_failure().unwrap();
        assert_eq!(failure.tid, 7);
        let fault = failure.fault.unwrap();
        assert_eq!(fault.thread_id, 7);
        assert_eq!(fault.addr, Some(0));
        assert_eq!(fault.regs[0], 123);
        assert_eq!(mem.heap_allocated(), 0);
    }
    #[test]
    fn virtual_usb_driver_executes_blocking_arm_callbacks_and_echoes_exact_packets() {
        use crate::services::usb::{self, Link};
        let (mem, registry, shared, trace) = setup();
        let handle = shared.register_device(r"\\?\USB");
        // Callback sleeps through a real OS service, then transmits precisely
        // the bytes passed by the receive driver. No host response generator.
        let sleep = names::service_id_by_name("OSSleep").unwrap();
        let ioctl = names::service_id_by_name("DeviceIoControl").unwrap();
        let mut code = vec![
            0xe92d4030u32,
            0xe24dd004,
            0xe1a04000,
            0xe1a05001,
            0xe3a0000a,
            0, // mov r0,#10; bl sleep
            0xe24dd010,
            0xe3a00000,
            0xe58d0000,
            0xe58d0004,
            0xe58d0008,
            0xe58d000c,
            0xe1a03005,
            0xe1a02004,
            0, // ldr r0,handle
            0xe3a01c01,
            0xe2811002,
            0, // mov r1,#256; add #2; bl ioctl
            0xe28dd010,
            0xe28dd004,
            0xe8bd8030,
        ];
        let sleep_stub = code.len();
        code.extend([0xe92d0001, 0xe92d4000, 0xef000000 | sleep]);
        let ioctl_stub = code.len();
        code.extend([0xe92d0001, 0xe92d4000, 0xef000000 | ioctl]);
        let literal = code.len();
        code.push(handle);
        code[5] = 0xeb000000 | ((sleep_stub as u32 - 5 - 2) & 0xffffff);
        code[17] = 0xeb000000 | ((ioctl_stub as u32 - 17 - 2) & 0xffffff);
        code[14] = 0xe59f0000 | ((literal as u32 - 14 - 2) * 4);
        for (index, word) in code.into_iter().enumerate() {
            mem.write_u32(0x10000300 + index as u32 * 4, word).unwrap();
        }
        let workers = GuestWorkers::install(
            &mem,
            &registry,
            &shared,
            &trace,
            UnsupportedPolicy::Stop,
            100,
        );
        usb::install_worker(&mem, &shared).unwrap();
        shared.usb.enable(false, true);
        shared.usb.callback(false, 0x10000300);
        shared.usb.connect(Link::Computer);
        let packets: Vec<Vec<u8>> = [1, 64, 640]
            .into_iter()
            .map(|size| (0..size).map(|i| (i % 251) as u8).collect())
            .collect();
        for bytes in &packets {
            shared.usb.receive(false, bytes.clone()).unwrap();
        }
        for expected in &packets {
            let end = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(actual) = shared.usb.read(false) {
                    assert_eq!(&actual, expected);
                    break;
                }
                assert!(
                    Instant::now() < end,
                    "driver did not deliver callback: {:?}",
                    shared.take_thread_failure()
                );
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert_eq!(shared.usb.status().receive_packets, 0);
        assert_eq!(shared.usb.status().transmit_packets, 0);
        workers.shutdown();
        assert!(shared.take_thread_failure().is_none());
        assert!(
            trace
                .svc_totals()
                .iter()
                .any(|(id, calls)| *id == usb::RECEIVE_SVC && *calls >= packets.len() as u64)
        );
        assert!(
            collect_unsupported_hits(&trace, &registry).is_empty(),
            "The real private USB adapter was mislabeled as an unhandled vendor service"
        );
        // A genuinely unregistered service remains visible in the same report.
        trace.svc(0xF_FFF2, None, 0x1000_0100, 0, false, 0);
        let gaps = collect_unsupported_hits(&trace, &registry);
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].id, 0xF_FFF2);
        assert_eq!(gaps[0].calls, 1);
    }
    #[test]
    fn shutdown_rejects_new_spawns_and_releases_weak_spawner() {
        let (mem, registry, shared, trace) = setup();
        let workers = GuestWorkers::install(
            &mem,
            &registry,
            &shared,
            &trace,
            UnsupportedPolicy::Stop,
            100,
        );
        let spawner = shared.thread_spawner.lock().unwrap().clone().unwrap();
        workers.shutdown();
        spawner(10, 0x1000_0000, 0, 4096);
        assert!(shared.thread_handles.lock().unwrap().is_empty());
        let weak = Arc::downgrade(&shared);
        drop(workers);
        drop(shared);
        assert!(weak.upgrade().is_none());
        spawner(11, 0x1000_0000, 0, 4096);
    }
}
