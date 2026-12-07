//! Headless HP Prime G1 firmware emulator (Phase 2, milestone M2).
//!
//! Executes the original `armfir.elf` ARM firmware under the Unicorn engine
//! and services the firmware's OS calls (SVC-ABI of the Windows CE-derived
//! platform, `SDKLIB.DLL` export numbering) from the host.
//!
//! Architecture map:
//! - [`memory`]: host-backed guest memory blocks + dynamic heap
//! - [`firmware`]: ELF / OS-ROM loading, verified static memory map
//! - [`services`]: 742-entry service registry, verified SVC dispatch ABI
//! - [`engine`]: per-thread Unicorn engine, hooks, slice run loop
//! - [`trace`]: bounded structured diagnostics (human + JSONL)
//! - [`runner`]: boot orchestration, limits, heartbeat detection, report

pub mod appsuite;
pub mod calcverify;
pub mod checkpoint;
pub mod checkprog;
pub mod clipboard;
pub mod clock;
pub mod compiler;
pub mod cpu_state;
pub mod direct;
pub mod display;
pub mod engine;
pub mod firmware;
pub mod framediff;
pub mod guest_call;
pub mod hpprgm;
mod image_time;
pub mod import;
pub mod keys;
pub mod memory;
pub mod progverify;
pub mod recovery;
pub mod runner;
pub mod runprog;
pub mod runtime;
pub mod runtime_value;
pub mod safepoint;
pub mod script;
pub mod services;
pub mod session;
pub mod sha256;
pub mod slice;
pub mod storage;
pub mod synthetic_snapshot;
pub mod trace;
pub mod verify;

pub use runner::{Outcome, RunConfig, RunReport, RunSummary};
