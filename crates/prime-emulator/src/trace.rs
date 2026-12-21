//! Structured, bounded diagnostics: human-readable lines on stderr plus an
//! optional machine-readable JSONL stream, with bounded ring buffers and
//! per-service call counters. Hot-path cost is one counter bump per SVC
//! when full SVC tracing is off.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use serde_json::json;
pub mod image;

/// Categories every diagnostic event falls into. Kept closed so the report
/// stays mechanically checkable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum EventKind {
    Stage,
    Map,
    SvcCall,
    SvcUnsupported,
    Fault,
    Thread,
    Heartbeat,
    Limit,
    Info,
}

impl EventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            EventKind::Stage => "stage",
            EventKind::Map => "map",
            EventKind::SvcCall => "svc_call",
            EventKind::SvcUnsupported => "svc_unsupported",
            EventKind::Fault => "fault",
            EventKind::Thread => "thread",
            EventKind::Heartbeat => "heartbeat",
            EventKind::Limit => "limit",
            EventKind::Info => "info",
        }
    }
}

#[derive(Clone, Debug)]
pub struct TraceConfig {
    /// Write every SVC invocation as JSON (default off: counters only).
    pub svc_trace: bool,
    /// Per-instruction code-hook tracing (default off; heavy).
    pub code_trace: bool,
    /// JSONL output path; `None` disables the file stream.
    pub jsonl_path: Option<PathBuf>,
    /// 0 = quiet, 1 = stages/faults/heartbeat, 2 = + SVC summaries, 3 = all.
    pub verbosity: u8,
    /// Cap on retained human-readable ring entries.
    pub ring_capacity: usize,
    /// Record every guest file-service call (paths, modes, byte counts,
    /// directory searches) for the report (`--trace-fs`).
    pub fs_trace: bool,
    /// Passive, version-pinned M6 Check observations.
    pub compiler: bool,
    /// M7 runtime observation, enabled only for the pinned firmware.
    pub runtime: bool,
}

impl Default for TraceConfig {
    fn default() -> Self {
        TraceConfig {
            svc_trace: false,
            code_trace: false,
            jsonl_path: None,
            verbosity: 1,
            ring_capacity: 4096,
            fs_trace: false,
            compiler: false,
            runtime: false,
        }
    }
}

/// One human-readable log line retained for the final report.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct RingEntry {
    pub seq: u64,
    pub kind: EventKind,
    pub message: String,
}

/// A copied observation, never a resumable CPU context. Published only by
/// the engine's owner; `svc_entry` may be followed by a long host wait.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ThreadObservation {
    pub thread_id: u32,
    pub sequence: u64,
    pub observed_ms: f64,
    pub boundary: String,
    pub registers: [u32; 16],
    pub cpsr: u32,
    pub instructions_lower_bound: Option<u64>,
    pub last_slice_exact: bool,
}

pub struct TraceHub {
    cfg: TraceConfig,
    threads: Mutex<std::collections::BTreeMap<u32, ThreadObservation>>,
    thread_observations_dropped: AtomicU64,
    start: Instant,
    elapsed_before: std::time::Duration,
    jsonl: Mutex<Option<BufWriter<File>>>,
    /// Records written since the JSONL file was last flushed, and when
    /// (milliseconds after `start`): a crash loses at most about a second.
    jsonl_unflushed: AtomicU64,
    jsonl_flushed_ms: AtomicU64,
    ring: Mutex<Vec<RingEntry>>,
    ring_dropped: AtomicU64,
    seq: AtomicU64,
    /// Ring of recently executed guest PCs (instruction tracing).
    code_ring: Mutex<std::collections::VecDeque<u32>>,
    /// Total watchpoint hits (the log itself is capped by `watch_hit`).
    watch_count: Mutex<u64>,
    probe_count: Mutex<u64>,
    /// (svc_id, caller_pc) -> invocation count; the raw data behind both the
    /// "unsupported services" report and heartbeat detection.
    call_sites: Mutex<HashMap<(u32, u32), u64>>,
    svc_totals: Mutex<HashMap<u32, u64>>,
    /// First hit of each unsupported (svc_id, caller_pc), in order: the
    /// live session reports each one, since ZeroReturn substitutes a result.
    unsupported_sites: Mutex<Vec<(u32, Option<String>, u32)>>,
    /// `--trace-fs` events (bounded at [`FS_LOG_CAP`]).
    fs_log: Mutex<Vec<serde_json::Value>>,
    fs_dropped: AtomicU64,
    /// Index of the key-script step being processed (`u64::MAX`: none),
    /// stamped on file-service events.
    script_step: AtomicU64,
    pub compiler: Option<crate::compiler::Observer>,
    pub runtime: Option<crate::runtime::Observer>,
}

/// Retained file-service events; later ones are counted, not kept.
pub const FS_LOG_CAP: usize = 50_000;

impl TraceHub {
    pub fn new(cfg: TraceConfig) -> std::io::Result<TraceHub> {
        let file = match &cfg.jsonl_path {
            Some(p) => {
                if let Some(parent) = p.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                Some(BufWriter::new(File::create(p)?))
            }
            None => None,
        };
        Ok(TraceHub {
            threads: Mutex::new(Default::default()),
            thread_observations_dropped: AtomicU64::new(0),
            compiler: cfg.compiler.then(crate::compiler::Observer::default),
            runtime: cfg.runtime.then(crate::runtime::Observer::default),
            cfg,
            start: Instant::now(),
            elapsed_before: std::time::Duration::ZERO,
            jsonl: Mutex::new(file),
            jsonl_unflushed: AtomicU64::new(0),
            jsonl_flushed_ms: AtomicU64::new(0),
            ring: Mutex::new(Vec::new()),
            ring_dropped: AtomicU64::new(0),
            seq: AtomicU64::new(0),
            code_ring: Mutex::new(std::collections::VecDeque::new()),
            watch_count: Mutex::new(0),
            probe_count: Mutex::new(0),
            call_sites: Mutex::new(HashMap::new()),
            svc_totals: Mutex::new(HashMap::new()),
            unsupported_sites: Mutex::new(Vec::new()),
            fs_log: Mutex::new(Vec::new()),
            fs_dropped: AtomicU64::new(0),
            script_step: AtomicU64::new(u64::MAX),
        })
    }

    /// Disabled tracing performs no register reads, allocation or locking.
    pub fn thread_observation_enabled(&self) -> bool {
        self.cfg.svc_trace
    }

    pub fn note_thread(&self, mut observation: ThreadObservation) {
        if !self.thread_observation_enabled() {
            return;
        }
        let mut threads = self.threads.lock().unwrap();
        if threads.len() >= 128 && !threads.contains_key(&observation.thread_id) {
            self.thread_observations_dropped
                .fetch_add(1, Ordering::Relaxed);
            return;
        }
        observation.sequence = self.seq.fetch_add(1, Ordering::Relaxed);
        observation.observed_ms = self.elapsed_secs() * 1000.0;
        self.record(
            EventKind::Thread,
            format!("thread {} {}", observation.thread_id, observation.boundary),
            json!({"thread_observation": observation}),
        );
        threads.insert(observation.thread_id, observation);
    }

    /// Latest copied observations; timestamps expose stale/blocked threads.
    /// This does not pause guest execution or promise a coherent machine snapshot.
    pub fn thread_observations(&self) -> Vec<ThreadObservation> {
        self.threads.lock().unwrap().values().cloned().collect()
    }

    /// Bounded forensic data for headless consumers. Independently timestamped
    /// records are evidence, not an atomic snapshot of the calculator.
    pub fn diagnostic_bundle(&self) -> serde_json::Value {
        let (tail, omitted) =
            {
                let ring = self.ring.lock().unwrap();
                let tail: Vec<_> = ring.iter().rev().take(64).rev().map(|e|
                json!({"sequence": e.seq, "kind": e.kind.as_str(), "message": e.message})
            ).collect();
                (tail, ring.len().saturating_sub(64))
            };
        json!({
            "schema_version": 1,
            "elapsed_ms": self.elapsed_secs()*1000.0,
            "coherent_machine_snapshot": false,
            "register_observations_enabled": self.thread_observation_enabled(),
            "threads": self.thread_observations(),
            "thread_observations_dropped": self.thread_observations_dropped.load(Ordering::Relaxed),
            "trace_tail": tail,
            "trace_ring_dropped": self.ring_dropped(),
            "trace_tail_omitted": omitted,
            "last_code": self.last_code(64)
        })
    }

    pub fn config(&self) -> &TraceConfig {
        &self.cfg
    }

    /// The key-script step now being processed (stamped on fs events).
    pub fn set_script_step(&self, step: Option<usize>) {
        self.script_step
            .store(step.map_or(u64::MAX, |s| s as u64), Ordering::Relaxed);
    }

    pub fn script_step(&self) -> Option<usize> {
        let s = self.script_step.load(Ordering::Relaxed);
        (s != u64::MAX).then_some(s as usize)
    }

    /// True when guest file services should be recorded.
    pub fn fs_enabled(&self) -> bool {
        self.cfg.fs_trace
    }

    /// Records one guest file-service call (`--trace-fs`): `op` plus
    /// operation details, the calling thread and guest PC, and the time.
    pub fn fs(&self, op: &str, tid: u32, caller_pc: u32, mut detail: serde_json::Value) {
        if !self.cfg.fs_trace {
            return;
        }
        detail["op"] = json!(op);
        detail["tid"] = json!(tid);
        detail["pc"] = json!(caller_pc);
        detail["t"] = json!(self.elapsed_secs());
        let step = self.script_step.load(Ordering::Relaxed);
        detail["step"] = if step == u64::MAX {
            json!(null)
        } else {
            json!(step)
        };
        {
            let mut log = self.fs_log.lock().unwrap();
            if log.len() < FS_LOG_CAP {
                log.push(detail.clone());
            } else {
                self.fs_dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
        let message = format!("fs {op} {detail}");
        self.record(EventKind::Info, message, json!({ "fs": detail }));
    }

    /// The recorded file-service events and how many were dropped.
    pub fn fs_log(&self) -> (Vec<serde_json::Value>, u64) {
        (
            self.fs_log.lock().unwrap().clone(),
            self.fs_dropped.load(Ordering::Relaxed),
        )
    }

    /// Read only newly appended events. The cursor is an absolute count;
    /// overflow remains observable rather than silently trusting a stale catalog.
    pub fn fs_log_since(&self, cursor: usize) -> (Vec<serde_json::Value>, usize, u64) {
        let log = self.fs_log.lock().unwrap();
        let next = log.len();
        (
            log.get(cursor..).unwrap_or_default().to_vec(),
            next,
            self.fs_dropped.load(Ordering::Relaxed),
        )
    }

    pub fn elapsed_secs(&self) -> f64 {
        (self.elapsed_before + self.start.elapsed()).as_secs_f64()
    }

    fn record(&self, kind: EventKind, message: String, json: serde_json::Value) {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        let at = self.elapsed_secs();
        if let Some(w) = self.jsonl.lock().unwrap().as_mut() {
            let mut obj = json;
            obj["seq"] = json!(seq);
            obj["time"] = json!(at);
            obj["kind"] = json!(kind.as_str());
            let _ = writeln!(w, "{obj}");
            // Faults and heartbeats at once; otherwise every 256 records or
            // every second, so a crashed helper leaves a trace that ends
            // close to the crash.
            let unflushed = self.jsonl_unflushed.fetch_add(1, Ordering::Relaxed) + 1;
            let now_ms = self.start.elapsed().as_millis() as u64;
            let due = matches!(kind, EventKind::Fault | EventKind::Heartbeat)
                || unflushed >= 256
                || now_ms.saturating_sub(self.jsonl_flushed_ms.load(Ordering::Relaxed)) >= 1000;
            if due {
                let _ = w.flush();
                self.jsonl_unflushed.store(0, Ordering::Relaxed);
                self.jsonl_flushed_ms.store(now_ms, Ordering::Relaxed);
            }
        }
        let verbose_enough = match self.cfg.verbosity {
            0 => false,
            1 => matches!(
                kind,
                EventKind::Stage | EventKind::Fault | EventKind::Heartbeat | EventKind::Limit
            ),
            2 => !matches!(kind, EventKind::SvcCall),
            _ => true,
        };
        if verbose_enough {
            eprintln!("[{at:8.3}] {} {}", kind.as_str(), message);
        }
        let mut ring = self.ring.lock().unwrap();
        if ring.len() >= self.cfg.ring_capacity {
            ring.remove(0);
            self.ring_dropped.fetch_add(1, Ordering::Relaxed);
        }
        ring.push(RingEntry { seq, kind, message });
    }

    pub fn info(&self, msg: impl Into<String>) {
        self.record(EventKind::Info, msg.into(), json!({}));
    }

    pub fn stage(&self, stage: &str, detail: impl Into<String>) {
        self.record(
            EventKind::Stage,
            format!("{stage}: {}", detail.into()),
            json!({ "stage": stage }),
        );
    }

    pub fn map(&self, name: &str, vaddr: u32, size: usize) {
        self.record(
            EventKind::Map,
            format!("mapped '{name}' at {vaddr:#010X} ({size} bytes)"),
            json!({ "name": name, "vaddr": vaddr, "size": size }),
        );
    }

    pub fn fault(&self, detail: impl Into<String>, pc: u32) {
        let detail = detail.into();
        self.record(
            EventKind::Fault,
            format!("{detail} at pc={pc:#010X}"),
            json!({ "detail": detail_into(detail), "pc": pc }),
        );
    }

    pub fn thread_event(&self, detail: impl Into<String>) {
        self.record(EventKind::Thread, detail.into(), json!({}));
    }

    pub fn limit(&self, detail: impl Into<String>) {
        self.record(EventKind::Limit, detail.into(), json!({}));
    }

    /// Unsupported service call sites first hit after `seen` of them were
    /// already returned; advances `seen`.
    pub fn unsupported_sites_since(&self, seen: &mut usize) -> Vec<(u32, Option<String>, u32)> {
        let sites = self.unsupported_sites.lock().unwrap();
        let new = sites.get(*seen..).unwrap_or_default().to_vec();
        *seen = sites.len();
        new
    }

    pub fn heartbeat(&self, detail: impl Into<String>) {
        self.record(EventKind::Heartbeat, detail.into(), json!({}));
    }

    /// Count a service invocation. Cheap: two hash bumps. Detailed JSON per
    /// call is only emitted when `svc_trace` is enabled.
    pub fn svc(
        &self,
        id: u32,
        name: Option<&str>,
        caller_pc: u32,
        r0: u32,
        supported: bool,
        thread_id: u32,
    ) {
        *self.svc_totals.lock().unwrap().entry(id).or_insert(0) += 1;
        let first = {
            let mut sites = self.call_sites.lock().unwrap();
            let calls = sites.entry((id, caller_pc)).or_insert(0);
            *calls += 1;
            *calls == 1
        };
        if first && !supported {
            self.unsupported_sites
                .lock()
                .unwrap()
                .push((id, name.map(str::to_owned), caller_pc));
        }
        if self.cfg.svc_trace {
            self.record(
                if supported {
                    EventKind::SvcCall
                } else {
                    EventKind::SvcUnsupported
                },
                format!(
                    "svc {id:#07X} ({}) tid={thread_id} caller={caller_pc:#010X} r0={r0:#010X}",
                    name.unwrap_or("unknown"),
                ),
                json!({
                    "id": id,
                    "name": name,
                    "caller_pc": caller_pc,
                    "r0": r0,
                    "supported": supported,
                    "thread_id": thread_id,
                }),
            );
        } else if !supported {
            // Unsupported hits are always individually visible, even with
            // per-call tracing off: they are the worklist.
            self.record(
                EventKind::SvcUnsupported,
                format!(
                    "unsupported svc {id:#07X} ({}) caller={caller_pc:#010X} r0={r0:#010X}",
                    name.unwrap_or("unknown"),
                ),
                json!({ "id": id, "name": name, "caller_pc": caller_pc, "r0": r0, "thread_id": thread_id }),
            );
        }
    }

    /// Bounded log for synchronization/event lifecycle events (v2).
    pub fn sync_event(&self, what: &str, desc: u32, caller: u32, thread_id: u32) {
        if self.cfg.verbosity >= 2 {
            self.record(
                EventKind::Thread,
                format!("{what} desc={desc:#010X} tid={thread_id} caller={caller:#010X}"),
                json!({ "what": what, "desc": desc, "caller_pc": caller, "thread_id": thread_id }),
            );
        }
    }

    /// Bounded watchpoint hit log (first occurrences only).
    pub fn watch_hit(&self, addr: u32, size: usize, value: u32, pc: u32, lr: u32) {
        let mut hits = self.watch_count.lock().unwrap();
        *hits += 1;
        if *hits <= 64 {
            self.record(
                EventKind::Info,
                format!(
                    "watch: write {addr:#010X} ({size} bytes) = {value:#010X} at pc={pc:#010X} lr={lr:#010X}"
                ),
                json!({ "addr": addr, "size": size, "value": value, "pc": pc, "lr": lr }),
            );
        }
    }

    /// A `PRIME_PROBE_PCS` hit: r0-r4, lr, sp (bounded log).
    pub fn probe(&self, pc: u32, thread: u32, regs: [u32; 7]) {
        let mut hits = self.probe_count.lock().unwrap();
        *hits += 1;
        if *hits <= 4096 {
            let [r0, r1, r2, r3, r4, lr, sp] = regs;
            self.record(
                EventKind::Info,
                format!(
                    "probe {pc:#010X} t{thread} r0={r0:#010X} r1={r1:#010X} r2={r2:#010X} \
                     r3={r3:#010X} r4={r4:#010X} lr={lr:#010X} sp={sp:#010X}"
                ),
                json!({ "probe": pc, "thread": thread, "r0": r0, "r1": r1, "r2": r2,
                        "r3": r3, "r4": r4, "lr": lr, "sp": sp }),
            );
            // Probes are read after sessions that may end abruptly.
            if let Some(w) = self.jsonl.lock().unwrap().as_mut() {
                let _ = w.flush();
            }
        }
    }

    /// Total watchpoint hits (the individual log is capped by `watch_hit`).
    pub fn watch_hits(&self) -> u64 {
        *self.watch_count.lock().unwrap()
    }

    pub fn svc_totals(&self) -> Vec<(u32, u64)> {
        let mut v: Vec<(u32, u64)> = self
            .svc_totals
            .lock()
            .unwrap()
            .iter()
            .map(|(&k, &c)| (k, c))
            .collect();
        v.sort_by_key(|&(id, _)| id);
        v
    }

    /// Call-site counters: ((svc_id, caller_pc), count), descending by count.
    pub fn call_sites(&self) -> Vec<((u32, u32), u64)> {
        let mut v: Vec<_> = self
            .call_sites
            .lock()
            .unwrap()
            .iter()
            .map(|(&k, &c)| (k, c))
            .collect();
        v.sort_by_key(|&(_, c)| std::cmp::Reverse(c));
        v
    }

    pub fn call_site_count(&self, svc_id: u32, caller_pc: u32) -> u64 {
        *self
            .call_sites
            .lock()
            .unwrap()
            .get(&(svc_id, caller_pc))
            .unwrap_or(&0)
    }

    pub fn ring(&self) -> Vec<RingEntry> {
        self.ring.lock().unwrap().clone()
    }

    /// Record one executed guest PC (bounded ring, no output).
    pub fn note_code(&self, pc: u32) {
        let mut r = self.code_ring.lock().unwrap();
        if r.len() >= 8192 {
            r.pop_front();
        }
        r.push_back(pc);
    }

    /// The last `n` executed PCs, oldest first.
    pub fn last_code(&self, n: usize) -> Vec<u32> {
        let r = self.code_ring.lock().unwrap();
        r.iter().rev().take(n).rev().copied().collect()
    }

    pub fn ring_dropped(&self) -> u64 {
        self.ring_dropped.load(Ordering::Relaxed)
    }
}

fn detail_into(d: impl Into<String>) -> String {
    d.into()
}

#[cfg(test)]
mod incremental_fs_tests {
    use super::*;
    #[test]
    fn cursors_return_only_new_events_and_keep_overflow_visible() {
        let t = TraceHub::new(TraceConfig {
            fs_trace: true,
            verbosity: 0,
            ..Default::default()
        })
        .unwrap();
        t.fs("first", 0, 0, json!({}));
        let (first, cursor, dropped) = t.fs_log_since(0);
        assert_eq!((first.len(), cursor, dropped), (1, 1, 0));
        assert!(t.fs_log_since(cursor).0.is_empty());
        t.fs("second", 0, 0, json!({}));
        let (next, cursor, _) = t.fs_log_since(cursor);
        assert_eq!(next.len(), 1);
        assert_eq!(next[0]["op"], "second");
        t.fs_dropped.store(1, Ordering::Relaxed);
        assert_eq!(t.fs_log_since(cursor).2, 1);
        assert_eq!(t.fs_log_since(usize::MAX).1, cursor);
    }
}

#[cfg(test)]
mod thread_observation_tests {
    use super::*;
    fn observation(id: u32) -> ThreadObservation {
        ThreadObservation {
            thread_id: id,
            sequence: 0,
            observed_ms: 0.0,
            boundary: "svc_entry".into(),
            registers: [id; 16],
            cpsr: 0x10,
            instructions_lower_bound: None,
            last_slice_exact: false,
        }
    }
    #[test]
    fn disabled_observations_are_empty() {
        let t = TraceHub::new(TraceConfig {
            verbosity: 0,
            ..Default::default()
        })
        .unwrap();
        t.note_thread(observation(1));
        assert!(t.thread_observations().is_empty());
    }
    #[test]
    fn bounded_latest_observations_keep_sequence_and_raw_registers() {
        let t = TraceHub::new(TraceConfig {
            svc_trace: true,
            verbosity: 0,
            ..Default::default()
        })
        .unwrap();
        for id in 0..200 {
            t.note_thread(observation(id));
        }
        assert_eq!(t.thread_observations().len(), 128);
        assert_eq!(t.diagnostic_bundle()["thread_observations_dropped"], 72);
        let old = t.thread_observations()[0].sequence;
        let mut updated = observation(0);
        updated.registers[15] = 0x1234;
        t.note_thread(updated);
        let copied = t.thread_observations();
        assert!(copied[0].sequence > old);
        assert_eq!(copied[0].registers[15], 0x1234);
        assert!(copied[0].instructions_lower_bound.is_none());
    }
}
