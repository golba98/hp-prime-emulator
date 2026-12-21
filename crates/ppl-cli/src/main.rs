//! `ppl`: native HP Prime PPL emulator.

mod cmd;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "ppl",
    version,
    long_version = ppl_diag::long_version!(),
    about = "HP Prime G1 PPL emulator",
    long_about = None
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run a program headlessly (PRINT to stdout, optional PNG).
    Run(Box<cmd::unified::RunCommand>),
    /// Validate a program without running it.
    Check(cmd::unified::CheckCommand),
    /// Check local execution setup without booting firmware or accessing USB.
    Doctor(cmd::doctor::DoctorOpts),
    /// Inspect or execute isolated synthetic FullSystem hardware diagnostics.
    FullSystem(cmd::full_system::Options),
    /// List built-in commands and their emulation status.
    Commands(cmd::commands::CommandsOpts),
    /// Detect and talk to a physical HP Prime over USB.
    Device(cmd::device::DeviceOpts),
    /// Compare emulation with hardware or evidence.
    Compare(cmd::compare::CompareOpts),
    /// Run strict multi-backend scenarios or replay qualified physical captures.
    Differential(cmd::differential::DifferentialOpts),
    /// Prepare, seal and validate scenario captures offline; never opens USB.
    Capture(cmd::capture::CaptureOpts),
    /// Run an interactive step debugger.
    Debug(cmd::debug::DebugOpts),
    /// Shrink a program while a test command still passes: a minimal
    /// reproduction of a bug.
    Reduce(cmd::reduce::ReduceOpts),
    /// Launch the native graphical calculator window.
    Gui(cmd::gui::GuiOpts),
    /// Open the calculator alone in a borderless window (IDE on demand).
    Calc(cmd::gui::CalcOpts),
    /// Open a program on the authentic-firmware calculator: imports it,
    /// runs the firmware Check, and offers Run with keyboard/touch input.
    Show(cmd::gui::ShowOpts),
    /// Generate test corpora, run campaigns, import real-world programs.
    Test(cmd::test::TestOpts),
    /// Compare editor diagnostics with authentic HP Prime Check results.
    DiagParity(cmd::diag_parity::DiagParityOpts),
    /// Press the same keys on Native PPL and the G1 firmware and compare the screens exactly
    Parity(cmd::parity::ParityOpts),
}

const SUBCOMMANDS: &[&str] = &[
    "run",
    "check",
    "commands",
    "doctor",
    "full-system",
    "gui",
    "calc",
    "show",
    "debug",
    "reduce",
    "device",
    "compare",
    "differential",
    "capture",
    "test",
    "diag-parity",
    "parity",
    "help",
    "-h",
    "--help",
    "-V",
    "--version",
];

fn device_action(argv: &[String]) -> Option<&str> {
    if argv.get(1).map(String::as_str) != Some("device") {
        return None;
    }
    let mut args = argv.iter().skip(2);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--log"
            | "--trace"
            | "--device"
            | "--remote-dir"
            | "--remote-timeout-secs"
            | "--control-socket" => {
                args.next();
            }
            s if s.starts_with('-') => {}
            action => return Some(action),
        }
    }
    None
}

fn main() -> ExitCode {
    ppl_diag::build::register(ppl_diag::build_info!());
    ppl_diag::crash::install("ppl");
    // `ppl file.hpprgm …` (the Python-era form) means `ppl run file.hpprgm …`.
    let mut argv: Vec<String> = std::env::args().collect();
    if argv.len() > 1 && !SUBCOMMANDS.contains(&argv[1].as_str()) {
        argv.insert(1, "run".into());
    }
    let cli = match Cli::try_parse_from(&argv) {
        Ok(cli) => cli,
        Err(error)
            if error.use_stderr()
                && argv.get(1).is_some_and(|s| s == "device")
                && argv.iter().any(|s| s == "--json")
                && matches!(
                    device_action(&argv),
                    Some("programs" | "ui" | "control" | "diagnose" | "run-file" | "debug")
                ) =>
        {
            println!(
                "{}",
                serde_json::json!({"schema_version":1,"status":"invalid_input",
                "execution_confirmed":false,"uploaded":false,"check_executed":false,
                "error":{"kind":"invalid_input","message":error.to_string(),"exit_code":2}})
            );
            return ExitCode::from(2);
        }
        Err(error)
            if error.use_stderr()
                && argv.get(1).is_some_and(|s| s == "device")
                && argv.iter().any(|s| s == "delete")
                && argv.iter().any(|s| s == "--json") =>
        {
            println!(
                "{}",
                serde_json::json!({"schema_version":1,"operation":"delete","backup_created":false,"deletion_confirmed":false,"execution_confirmed":false,"error":error.to_string()})
            );
            return ExitCode::from(2);
        }
        Err(error)
            if error.use_stderr()
                && matches!(argv.get(1).map(String::as_str), Some("run" | "check"))
                && argv.iter().any(|s| s == "--json") =>
        {
            let engine_arg = argv
                .windows(2)
                .find(|a| a[0] == "--engine")
                .map(|a| a[1].as_str())
                .or_else(|| argv.iter().find_map(|a| a.strip_prefix("--engine=")));
            let mut report = ppl_engine::Report::new(
                if engine_arg == Some("firmware") {
                    ppl_engine::Engine::Firmware
                } else {
                    ppl_engine::Engine::Native
                },
                if argv.get(1).is_some_and(|s| s == "check") {
                    ppl_engine::Operation::Check
                } else {
                    ppl_engine::Operation::Run
                },
            );
            report.requested_engine = engine_arg.map(str::to_owned);
            if engine_arg.is_some_and(|e| !matches!(e, "native" | "firmware")) {
                report.engine = None;
            }
            report.fail(
                ppl_engine::Status::InvalidRequest,
                "arguments",
                error.to_string(),
            );
            println!("{}", serde_json::to_string(&report).unwrap());
            return ExitCode::from(2);
        }
        Err(error) => error.exit(),
    };
    // The desktop programs keep a log file: their stderr is usually not seen.
    let log = if matches!(
        cli.command,
        Command::Gui(_) | Command::Calc(_) | Command::Show(_)
    ) {
        ppl_diag::log::Options::with_file("ppl-gui")
    } else {
        ppl_diag::log::Options::stderr_only("ppl")
    };
    ppl_diag::log::init(log);
    let code = match cli.command {
        Command::Run(o) => cmd::unified::run(*o),
        Command::Check(o) => cmd::unified::check(o),
        Command::Doctor(o) => cmd::doctor::run(o),
        Command::FullSystem(o) => cmd::full_system::run(o),
        Command::Commands(o) => cmd::commands::list(o),
        Command::Device(o) => cmd::device::run(o),
        Command::Compare(o) => cmd::compare::run(o),
        Command::Differential(o) => cmd::differential::run(o),
        Command::Capture(o) => cmd::capture::run(o),
        Command::Debug(o) => cmd::debug::run(o),
        Command::Reduce(o) => cmd::reduce::run(o),
        Command::Gui(o) => cmd::gui::run(o),
        Command::Calc(o) => cmd::gui::calc(o),
        Command::Show(o) => cmd::gui::show(o),
        Command::Test(o) => cmd::test::run(o),
        Command::DiagParity(o) => cmd::diag_parity::run(o),
        Command::Parity(o) => cmd::parity::run(o),
    };
    ExitCode::from(code)
}
