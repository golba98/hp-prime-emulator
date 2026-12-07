//! Bounding one run of guest execution to an instruction budget.
//!
//! Unicorn's own bound (`uc_emu_start` with a count) installs a hook on every
//! instruction. On Apple Silicon, Unicorn 2.1 wraps each hook call in the
//! thread's JIT write-protection switch (`pthread_jit_write_protect_np` and a
//! system-register read), which leaves the guest too slow for the firmware's
//! animated first-run screen ever to go idle: boot then fails with "boot event
//! loop was not ready".
//!
//! [`SliceAccounting::Block`] bounds a slice with one hook per translated
//! block instead. A slice then ends at the first block boundary at or after
//! its budget, and the number of instructions it ran is still exact. Slices
//! shorter than [`EXACT_BELOW`] are steps that must end on one instruction,
//! and keep Unicorn's count.

use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

use unicorn_engine::{RegisterARM, Unicorn, uc_error};

/// Environment override: `instruction` or `block`.
pub const ACCOUNTING_ENV: &str = "PRIME_EMULATOR_SLICE_ACCOUNTING";

/// Slices shorter than this end on the exact instruction under either
/// accounting. They are single steps and short probes, where a whole extra
/// block (up to 512 instructions in Unicorn) would change what is observed;
/// the run loops use slices of 10,000 instructions and more.
pub const EXACT_BELOW: usize = 1024;

/// How a slice of guest execution is bounded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliceAccounting {
    /// Unicorn counts every instruction; a slice ends exactly on its budget.
    Instruction,
    /// A hook per block counts the block's instructions; a slice ends at the
    /// first block boundary at or after its budget. Slices shorter than
    /// [`EXACT_BELOW`] are counted by Unicorn and end exactly.
    Block,
}

impl SliceAccounting {
    /// Block accounting where the per-instruction hook is pathologically slow
    /// (Apple Silicon); Unicorn's count elsewhere, as verified on Linux.
    pub const PLATFORM_DEFAULT: Self = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Self::Block
    } else {
        Self::Instruction
    };

    fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "instruction" => Some(Self::Instruction),
            "block" => Some(Self::Block),
            _ => None,
        }
    }

    /// The accounting for this process: [`ACCOUNTING_ENV`] when it names one,
    /// otherwise the platform default. An unknown value is reported once.
    pub fn selected() -> Self {
        static SELECTED: OnceLock<SliceAccounting> = OnceLock::new();
        *SELECTED.get_or_init(|| match std::env::var(ACCOUNTING_ENV) {
            Ok(value) if !value.trim().is_empty() => Self::parse(&value).unwrap_or_else(|| {
                eprintln!(
                    "{ACCOUNTING_ENV}={value:?} is not `instruction` or `block`; using the default"
                );
                Self::PLATFORM_DEFAULT
            }),
            _ => Self::PLATFORM_DEFAULT,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Instruction => "instruction",
            Self::Block => "block",
        }
    }
}

/// The budget of the slice an engine is running, shared with its block hook.
/// Only the engine's own thread touches it.
#[derive(Debug, Default)]
pub struct BlockBudget {
    armed: AtomicBool,
    remaining: AtomicI64,
    exhausted: AtomicBool,
    /// Blocks translated without Unicorn's instruction hook may be cached.
    uncounted_blocks: AtomicBool,
}

/// Instructions Unicorn translates for the block at `address`.
///
/// ARM instructions are four bytes. An ARMv5T core has no 32-bit Thumb
/// encodings, but Unicorn translates a BL/BLX prefix and suffix that lie in
/// one block as a single instruction. A call ends its block, so such a pair
/// can only be the block's last four bytes.
fn block_instructions(uc: &Unicorn<'_, ()>, address: u64, size: u32) -> i64 {
    let thumb = uc.reg_read(RegisterARM::CPSR).unwrap_or(0) & (1 << 5) != 0;
    if !thumb {
        return i64::from(size / 4);
    }
    let units = i64::from(size / 2);
    if size >= 4 {
        // High byte of the little-endian unit four bytes before the end:
        // 0b11110xxx is the BL/BLX prefix.
        let mut high = [0u8];
        if uc
            .mem_read(address + u64::from(size) - 3, &mut high)
            .is_ok()
            && high[0] >> 3 == 0x1e
        {
            return units - 1;
        }
    }
    units
}

/// Install the block hook that enforces `budget` on `engine`.
///
/// Every later start of this engine must go through [`run`]: Unicorn keeps
/// blocks translated without its instruction hook, so a counted
/// `uc_emu_start` after an uncounted one would never reach its count unless
/// the translation cache is dropped first, as [`run`] does.
pub fn install(engine: &mut Unicorn<'_, ()>, budget: Arc<BlockBudget>) -> Result<(), uc_error> {
    engine.add_block_hook(1, 0, move |uc: &mut Unicorn<'_, ()>, address, size| {
        if !budget.armed.load(Ordering::Relaxed) {
            return;
        }
        let remaining = budget.remaining.load(Ordering::Relaxed);
        if remaining <= 0 {
            // Unicorn tests the stop request before the block's first
            // instruction, so this block does not run.
            budget.exhausted.store(true, Ordering::Relaxed);
            let _ = uc.emu_stop();
            return;
        }
        budget.remaining.store(
            remaining - block_instructions(uc, address, size),
            Ordering::Relaxed,
        );
    })?;
    Ok(())
}

/// What one bounded run did.
pub struct SliceRun {
    pub result: Result<(), uc_error>,
    /// Instructions executed, when the run went on until its budget ended it.
    /// `None` when something else ended it first (a service call, a fault, a
    /// stop request): the count is then unknown, as it always was.
    pub executed: Option<u64>,
}

/// Run `engine` from `begin` for `instructions` instructions: exactly that
/// many with [`SliceAccounting::Instruction`] or below [`EXACT_BELOW`],
/// otherwise up to the end of the block that reaches the budget.
///
/// With [`SliceAccounting::Block`], `budget` must be the one given to
/// [`install`] for this engine.
pub fn run(
    engine: &mut Unicorn<'_, ()>,
    accounting: SliceAccounting,
    budget: &BlockBudget,
    begin: u64,
    instructions: usize,
) -> SliceRun {
    match accounting {
        SliceAccounting::Instruction => counted(engine, begin, instructions),
        SliceAccounting::Block if instructions < EXACT_BELOW => {
            // Unicorn drops its cache when it goes from counted to uncounted
            // runs, but not the other way round.
            if budget.uncounted_blocks.swap(false, Ordering::Relaxed)
                && let Err(error) = engine.ctl_flush_tb()
            {
                return SliceRun {
                    result: Err(error),
                    executed: None,
                };
            }
            counted(engine, begin, instructions)
        }
        SliceAccounting::Block => by_blocks(engine, budget, begin, instructions),
    }
}

/// Unicorn's own bound: a hook on every instruction.
fn counted(engine: &mut Unicorn<'_, ()>, begin: u64, instructions: usize) -> SliceRun {
    let result = engine.emu_start(begin, 0, 0, instructions);
    let executed = result.is_ok().then_some(instructions as u64);
    SliceRun { result, executed }
}

/// The block hook's bound.
fn by_blocks(
    engine: &mut Unicorn<'_, ()>,
    budget: &BlockBudget,
    begin: u64,
    instructions: usize,
) -> SliceRun {
    let requested = i64::try_from(instructions).unwrap_or(i64::MAX);
    budget.remaining.store(requested, Ordering::Relaxed);
    budget.exhausted.store(false, Ordering::Relaxed);
    budget.uncounted_blocks.store(true, Ordering::Relaxed);
    budget.armed.store(true, Ordering::Relaxed);
    // No count: Unicorn installs no per-instruction hook.
    let result = engine.emu_start(begin, 0, 0, 0);
    budget.armed.store(false, Ordering::Relaxed);
    let executed = (result.is_ok() && budget.exhausted.load(Ordering::Relaxed))
        .then(|| (requested - budget.remaining.load(Ordering::Relaxed)) as u64);
    SliceRun { result, executed }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicorn_engine::ArmCpuModel;
    use unicorn_engine::unicorn_const::{Arch, Mode, Prot};

    const BASE: u64 = 0x1_0000;

    fn engine(code_at: u64, code: &[u8]) -> Unicorn<'static, ()> {
        let mut uc = Unicorn::new(Arch::ARM, Mode::ARM).unwrap();
        uc.ctl_set_cpu_model(ArmCpuModel::Model_926 as i32).unwrap();
        uc.mem_map(BASE, 0x4000, Prot::ALL).unwrap();
        uc.mem_write(code_at, code).unwrap();
        uc
    }

    fn state(uc: &Unicorn<'_, ()>) -> [u64; 5] {
        [
            RegisterARM::R0,
            RegisterARM::R1,
            RegisterARM::LR,
            RegisterARM::PC,
            RegisterARM::CPSR,
        ]
        .map(|r| uc.reg_read(r).unwrap())
    }

    /// Runs `code` under block accounting for `budget` instructions, then
    /// replays the reported count with Unicorn's own instruction count on a
    /// fresh engine. Both must end in the same state.
    fn block_run_matches_unicorns_count(
        code_at: u64,
        code: &[u8],
        begin: u64,
        budget: usize,
    ) -> u64 {
        let mut blocks = engine(code_at, code);
        let shared = Arc::new(BlockBudget::default());
        install(&mut blocks, shared.clone()).unwrap();
        let run = by_blocks(&mut blocks, &shared, begin, budget);
        run.result.unwrap();
        let executed = run.executed.expect("the budget ends the run");
        assert!(executed >= budget as u64, "{executed} < {budget}");
        assert!(
            executed < budget as u64 + 16,
            "{executed} overshoots {budget}"
        );

        let mut counted = engine(code_at, code);
        counted.emu_start(begin, 0, 0, executed as usize).unwrap();
        assert_eq!(
            state(&blocks),
            state(&counted),
            "after {executed} instructions"
        );
        executed
    }

    #[test]
    fn an_arm_slice_ends_before_the_block_that_would_exceed_it() {
        // loop: ADD R0,R0,#1; ADD R1,R1,#2; B loop — three instructions a block.
        let code = [
            0x01, 0x00, 0x80, 0xe2, 0x02, 0x10, 0x81, 0xe2, 0xfc, 0xff, 0xff, 0xea,
        ];
        let executed = block_run_matches_unicorns_count(BASE, &code, BASE, 100);
        // 34 whole blocks: the 34th starts with one instruction of budget left.
        assert_eq!(executed, 102);
    }

    /// Thumb: `loop: ADDS R0,#1; BL func; B loop` and `func: ADDS R1,#1; BX LR`.
    fn thumb_loop() -> Vec<u8> {
        vec![
            0x01, 0x30, // adds r0, #1
            0x00, 0xf0, 0x01, 0xf8, // bl func
            0xfb, 0xe7, // b loop
            0x01, 0x31, // func: adds r1, #1
            0x70, 0x47, // bx lr
        ]
    }

    #[test]
    fn a_thumb_call_pair_counts_as_unicorn_counts_it() {
        for budget in [1, 2, 3, 4, 5, 7, 50, 1001] {
            block_run_matches_unicorns_count(BASE, &thumb_loop(), BASE | 1, budget);
        }
    }

    #[test]
    fn a_thumb_call_split_by_a_page_boundary_counts_as_unicorn_counts_it() {
        // Put the BL prefix on the last two bytes of a 1 KiB and of a 4 KiB
        // page: Unicorn then translates prefix and suffix separately.
        for page_end in [BASE + 0x400, BASE + 0x1000] {
            let start = page_end - 4; // adds (2 bytes), then the prefix
            for budget in [1, 2, 3, 4, 5, 6, 40] {
                block_run_matches_unicorns_count(start, &thumb_loop(), start | 1, budget);
            }
        }
    }

    #[test]
    fn a_run_ended_by_something_else_reports_no_count() {
        // MOV R0,#1; then an undefined instruction.
        let code = [0x01, 0x00, 0xa0, 0xe3, 0xf0, 0x00, 0xf0, 0xe7];
        let mut uc = engine(BASE, &code);
        let shared = Arc::new(BlockBudget::default());
        install(&mut uc, shared.clone()).unwrap();
        let run = by_blocks(&mut uc, &shared, BASE, 1000);
        assert!(run.result.is_err());
        assert_eq!(run.executed, None);
    }

    #[test]
    fn consecutive_slices_resume_where_the_last_one_stopped() {
        let code = thumb_loop();
        let mut blocks = engine(BASE, &code);
        let shared = Arc::new(BlockBudget::default());
        install(&mut blocks, shared.clone()).unwrap();
        let mut total = 0;
        for _ in 0..25 {
            let thumb = blocks.reg_read(RegisterARM::CPSR).unwrap() & (1 << 5) != 0;
            let begin = if total == 0 {
                BASE | 1
            } else {
                blocks.reg_read(RegisterARM::PC).unwrap() | u64::from(thumb)
            };
            let run = by_blocks(&mut blocks, &shared, begin, 7);
            run.result.unwrap();
            total += run.executed.unwrap();
        }
        let mut counted = engine(BASE, &code);
        counted.emu_start(BASE | 1, 0, 0, total as usize).unwrap();
        assert_eq!(
            state(&blocks),
            state(&counted),
            "after {total} instructions"
        );
    }

    /// The address to resume `uc` at, with the Thumb bit Unicorn expects.
    fn resume(uc: &Unicorn<'_, ()>) -> u64 {
        let thumb = uc.reg_read(RegisterARM::CPSR).unwrap() & (1 << 5) != 0;
        uc.reg_read(RegisterARM::PC).unwrap() | u64::from(thumb)
    }

    #[test]
    fn short_slices_between_long_ones_end_on_the_exact_instruction() {
        let code = thumb_loop();
        let mut mixed = engine(BASE, &code);
        let shared = Arc::new(BlockBudget::default());
        install(&mut mixed, shared.clone()).unwrap();
        let mut total = 0;
        let mut begin = BASE | 1;
        // Long, short, long, short, short: every change of bound, both ways.
        for budget in [EXACT_BELOW + 500, 1, EXACT_BELOW, 3, 2] {
            let run = run(&mut mixed, SliceAccounting::Block, &shared, begin, budget);
            run.result.unwrap();
            let executed = run.executed.unwrap();
            if budget < EXACT_BELOW {
                assert_eq!(executed, budget as u64);
            } else {
                assert!(executed >= budget as u64);
            }
            total += executed;
            begin = resume(&mixed);
            let mut counted = engine(BASE, &code);
            counted.emu_start(BASE | 1, 0, 0, total as usize).unwrap();
            assert_eq!(state(&mixed), state(&counted), "after {total} instructions");
        }
    }

    #[test]
    fn the_accounting_names_parse() {
        assert_eq!(
            SliceAccounting::parse(" Block "),
            Some(SliceAccounting::Block)
        );
        assert_eq!(
            SliceAccounting::parse("instruction"),
            Some(SliceAccounting::Instruction)
        );
        assert_eq!(SliceAccounting::parse("fast"), None);
        for accounting in [SliceAccounting::Block, SliceAccounting::Instruction] {
            assert_eq!(SliceAccounting::parse(accounting.name()), Some(accounting));
        }
    }
}
