//! A long slice may end past its budget, and what is saved there must resume.
//!
//! With block accounting (the default on Apple Silicon) a slice of
//! `EXACT_BELOW` instructions or more ends at the first block boundary at or
//! after its budget, so it can run up to one block further than asked. The
//! owner's instruction count must still be exact, and an execution image taken
//! at that boundary must continue in a fresh owner exactly as stepping would.
//!
//! The accounting is chosen once per process, so each one is checked in a
//! child process, on every platform.

use std::sync::Arc;

use prime_emulator::engine::{CpuThread, RunSliceOutcome};
use prime_emulator::memory::GuestMemory;
use prime_emulator::services::{Registry, SharedState, UnsupportedPolicy, handlers};
use prime_emulator::slice::{ACCOUNTING_ENV, EXACT_BELOW, SliceAccounting};
use prime_emulator::trace::{TraceConfig, TraceHub};
use unicorn_engine::RegisterARM;

const CODE: u32 = 0x1000_0000;
const STACK: u32 = 0x2000_8000;
/// Instructions in the guest's one block: 99 of arithmetic and the branch.
/// (Unicorn splits much longer straight-line code into several blocks.)
const BLOCK: u64 = 100;
const CHILD_ENV: &str = "PRIME_SLICE_RESTORE_CHILD";

/// ARM: `loop:` 33 × (`add r0,r0,#1; add r1,r1,r0; eor r2,r2,r1`), `b loop`.
/// The registers differ after every instruction, so a slice that stopped one
/// instruction early or late cannot go unnoticed.
fn program() -> Vec<u8> {
    let mut code = Vec::new();
    for _ in 0..33 {
        code.extend(0xe280_0001u32.to_le_bytes());
        code.extend(0xe081_1000u32.to_le_bytes());
        code.extend(0xe022_2001u32.to_le_bytes());
    }
    // Branch back over the 99 instructions: offset -(99 + 2) words.
    code.extend(0xeaff_ff9bu32.to_le_bytes());
    assert_eq!(code.len() as u64, BLOCK * 4);
    code
}

struct Owner {
    cpu: CpuThread,
    mem: Arc<GuestMemory>,
    shared: Arc<SharedState>,
}

fn owner() -> Owner {
    let mut mem = GuestMemory::new();
    mem.map("code", CODE, 0x2000).unwrap();
    mem.map("heap", 0x2000_0000, 0x10_000).unwrap();
    mem.set_heap(0x2000_0000, 0x10_000);
    mem.write_bytes(CODE, &program()).unwrap();
    let mem = Arc::new(mem);
    let mut registry = Registry::new();
    handlers::install(&mut registry);
    let shared = Arc::new(SharedState::new(
        std::env::temp_dir().join("prime-emulator-slice-restore-test"),
        "A:\\test".to_owned(),
    ));
    let cpu = CpuThread::new(
        mem.clone(),
        Arc::new(registry),
        shared.clone(),
        Arc::new(TraceHub::new(TraceConfig::default()).unwrap()),
        UnsupportedPolicy::Stop,
        0,
        Vec::new(),
    )
    .unwrap();
    Owner { cpu, mem, shared }
}

fn registers(cpu: &CpuThread) -> [u32; 5] {
    [
        cpu.reg(RegisterARM::R0),
        cpu.reg(RegisterARM::R1),
        cpu.reg(RegisterARM::R2),
        cpu.pc(),
        cpu.reg(RegisterARM::CPSR),
    ]
}

fn run(cpu: &mut CpuThread, instructions: usize) {
    match cpu.run_slice(instructions).unwrap() {
        RunSliceOutcome::Progress => {}
        RunSliceOutcome::Stopped(reason) => panic!("slice stopped: {reason:?}"),
    }
    assert!(cpu.counted_exact, "a slice ended by its budget is counted");
}

/// Advance by exactly `instructions`, in slices short enough to end on the
/// exact instruction under either accounting.
fn step(cpu: &mut CpuThread, mut instructions: u64) {
    let short = (EXACT_BELOW - 1) as u64;
    while instructions > 0 {
        let now = instructions.min(short);
        let before = cpu.instructions;
        run(cpu, now as usize);
        assert_eq!(cpu.instructions - before, now, "a short slice is exact");
        instructions -= now;
    }
}

/// The instructions a slice of `budget` runs from a block start.
fn expected(accounting: SliceAccounting, budget: u64) -> u64 {
    match accounting {
        SliceAccounting::Instruction => budget,
        SliceAccounting::Block => budget.div_ceil(BLOCK) * BLOCK,
    }
}

fn long_slice_then_restore(accounting: SliceAccounting) {
    assert_eq!(SliceAccounting::selected(), accounting);
    const FIRST: u64 = 5_050;
    const SECOND: u64 = 3_030;
    assert!(FIRST as usize >= EXACT_BELOW && SECOND as usize >= EXACT_BELOW);

    let mut long = owner();
    long.cpu.set_entry(CODE, STACK, 0).unwrap();
    run(&mut long.cpu, FIRST as usize);
    let first = long.cpu.instructions;
    // The budget ends in the middle of the 51st block, so block accounting
    // runs on to the end of that block: 50 instructions past the budget.
    assert_eq!(first, expected(accounting, FIRST));
    assert!((FIRST..FIRST + 512).contains(&first));

    let mut reference = owner();
    reference.cpu.set_entry(CODE, STACK, 0).unwrap();
    step(&mut reference.cpu, first);
    assert_eq!(registers(&long.cpu), registers(&reference.cpu));

    // Save where the long slice stopped and continue in a fresh owner.
    let image = long.cpu.execution_image().unwrap();
    assert_eq!(image.instructions, first);
    assert!(image.counted_exact);
    let mut restored = owner();
    let resources = restored
        .shared
        .sync_objects
        .lock()
        .unwrap()
        .image()
        .unwrap()
        .restore(restored.mem.clone())
        .unwrap();
    restored
        .cpu
        .restore_execution_image(image, &resources)
        .unwrap();
    assert_eq!(restored.cpu.instructions, first);
    assert_eq!(registers(&restored.cpu), registers(&reference.cpu));

    run(&mut restored.cpu, SECOND as usize);
    let second = restored.cpu.instructions - first;
    match accounting {
        // The image was taken mid-block; the count goes on from there.
        SliceAccounting::Instruction => assert_eq!(second, SECOND),
        // The image was taken at a block start.
        SliceAccounting::Block => assert_eq!(second, expected(accounting, SECOND)),
    }
    assert!((SECOND..SECOND + 512).contains(&second));
    step(&mut reference.cpu, second);
    assert_eq!(registers(&restored.cpu), registers(&reference.cpu));

    // A short slice after long ones still ends on the exact instruction.
    step(&mut restored.cpu, 7);
    step(&mut reference.cpu, 7);
    assert_eq!(registers(&restored.cpu), registers(&reference.cpu));
    println!("slice-restore-ok {} {first} {second}", accounting.name());
}

#[test]
fn a_long_slice_saved_and_restored_matches_exact_stepping() {
    for (accounting, counts) in [
        (SliceAccounting::Block, "5100 3100"),
        (SliceAccounting::Instruction, "5050 3030"),
    ] {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "long_slice_child", "--nocapture"])
            .env(CHILD_ENV, "1")
            .env(ACCOUNTING_ENV, accounting.name())
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success(),
            "{}: {stdout}\n{}",
            accounting.name(),
            String::from_utf8_lossy(&output.stderr)
        );
        let expected = format!("slice-restore-ok {} {counts}", accounting.name());
        assert!(stdout.contains(&expected), "{expected}: {stdout}");
    }
}

#[test]
fn long_slice_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    long_slice_then_restore(SliceAccounting::selected());
}
