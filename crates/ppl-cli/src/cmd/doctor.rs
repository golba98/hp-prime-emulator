//! Non-mutating checks for Native or firmware setup; no calculator interaction.
use clap::Args;
use ppl_engine::{Engine, firmware_options::AssetPaths, preflight};
use std::path::PathBuf;

#[derive(Debug, Args)]
pub struct DoctorOpts {
    #[arg(long, value_enum, default_value = "firmware")]
    pub engine: super::unified::EngineChoice,
    #[arg(long)]
    pub json: bool,
    /// Print a Markdown block for a bug report: builds, platform, checks,
    /// log and crash-report locations (home shown as `~`).
    #[arg(long, conflicts_with = "json")]
    pub bug_report: bool,
    #[arg(long)]
    pub firmware: Option<PathBuf>,
    #[arg(long)]
    pub factory_a: Option<PathBuf>,
    #[arg(long)]
    pub os_rom: Option<PathBuf>,
    #[arg(long)]
    pub init_data: Option<PathBuf>,
    #[arg(long)]
    pub firmware_runner: Option<PathBuf>,
}

pub fn run(options: DoctorOpts) -> u8 {
    let engine = match options.engine {
        super::unified::EngineChoice::Native => Engine::Native,
        super::unified::EngineChoice::Firmware => Engine::Firmware,
    };
    let report = preflight::inspect_with_helper(
        engine,
        AssetPaths {
            runner: options.firmware_runner,
            firmware: options.firmware,
            factory_a: options.factory_a,
            os_rom: options.os_rom,
            init_data: options.init_data,
        },
    );
    if options.json {
        println!("{}", serde_json::to_string(&report).unwrap());
    } else if options.bug_report {
        print!("{}", preflight::bug_report_markdown(&report, &[]));
    } else {
        println!("{}", report.summary());
        for check in &report.checks {
            println!(
                "{} {}: {}",
                preflight::status_label(check.status),
                check.component,
                check.message
            );
            if let Some(path) = &check.path {
                println!("  {}", path.display());
            }
        }
        println!();
        for (name, value) in ppl_diag::report::diagnostics_lines() {
            println!("{name}: {value}");
        }
    }
    if report.passed() { 0 } else { 2 }
}
