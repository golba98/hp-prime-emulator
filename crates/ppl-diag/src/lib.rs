//! Shared diagnostics for the emulator's programs and tests.
//!
//! - [`build`]: which commit and profile a binary was built from
//!   ([`build_info!`] in each binary, [`buildscript`] in its `build.rs`).
//! - [`paths`]: where logs and crash reports go (`PPL_DIAG_DIR`).
//! - [`log`] (feature `logging`): one `PPL_LOG` filter for every process,
//!   stderr and file sinks, and a ring of recent lines.
//! - [`crash`]: a panic hook that writes a report file.
//! - [`testing`]: visible skips, wall-clock scaling and
//!   failure artifacts for tests.
//!
//! Nothing here writes to stdout: the firmware helper's stdout carries its
//! session protocol.

pub mod build;
pub mod buildscript;
pub mod crash;
#[cfg(feature = "logging")]
pub mod log;
pub mod paths;
pub mod report;
pub mod ring;
pub mod testing;
pub mod time;

pub use build::BuildInfo;
