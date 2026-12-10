# Firmware research

How the original-firmware engine came to be: the upstream projects studied,
the firmware analysed, the main conclusions, and platform measurements. To set
the engine up, see [Original firmware](../guide/firmware.md); for the dated
milestone reports, see the [history](../history/README.md#firmware-engine).

## Research background

Research was performed against these upstream sources (isolated checkouts under
`scratch/research/`, never merged into project code):

| Source | Commit | Date | License |
|---|---|---|---|
| [PrimU2](https://github.com/telecomadm1145/PrimeU2) (reference HLE) | `461d994` | 2026-06-19 | GPL-2.0 |
| [qemuPrime](https://github.com/opcod3/qemuPrime) (S3C2416 machine for QEMU) | `32e891a` | 2021-08-17 | GPL-2.0 (QEMU) |
| [ripem](https://github.com/boricj/ripem) (3rd-party firmware, PRIME_OS.ROM format) | `531a570` | 2017-08-20 | BSD-style (LICENSE) |
| [hp-prime-kit](https://github.com/JordiRigau/hp-prime-kit) (PPL reference + .hpprgm format) | `7581215` | 2026-09-29 | (repo LICENSE) |
| [hpprime-pplcompile](https://github.com/pavlozs/hpprime-pplcompile) (.hpprgm container packer) | `cbb85d5` | 2026-05-24 | (repo) |

Firmware analyzed: official **HP Prime G1 Firmware 2.4.2 (2026-09-09)**
obtained from [hpcalc.org](https://www.hpcalc.org/details/7469) (HP's
distribution channel). Proprietary HP content — kept out of git
(`scratch/research/firmware/`), never redistributed.

## Reading list

| Document | Contents |
|---|---|
| [PHASE1_RESEARCH_REPORT.md](../history/PHASE1_RESEARCH_REPORT.md) | Executive summary, validation report, open questions |
| [PrimU2 source audit](primu2-source-audit.md) | How PrimU2 actually works, file by file, with source evidence |
| [Firmware architecture](firmware-architecture.md) | G1 firmware structure, verified formats, memory map |
| [PPL_COMPILER_RESEARCH.md](../history/PPL_COMPILER_RESEARCH.md) | What "compiling PPL" means on real hardware; feasibility of reusing HP's compiler |
| [FEDORA_COMPATIBILITY.md](../history/FEDORA_COMPATIBILITY.md) | Windows-dependency audit, Fedora toolchain evidence |
| [EMULATION_ARCHITECTURE.md](../history/EMULATION_ARCHITECTURE.md) | Architecture comparison (A/B/C), recommendation, Rust crate layout |
| [SVC_COVERAGE.md](../history/SVC_COVERAGE.md) | Service ID inventory: 742 declared, 85 implemented, gaps |
| [M2_IMPLEMENTATION_REPORT.md](../history/M2_IMPLEMENTATION_REPORT.md) | M2 outcome: what was built, verified startup state, findings |
| [M2_EXECUTION_TRACE.md](../history/M2_EXECUTION_TRACE.md) | Working command, live boot trace, quantitative evidence |
| [M2_SVC_IMPLEMENTATIONS.md](../history/M2_SVC_IMPLEMENTATIONS.md) | Service-by-service ledger with live call counts |
| [M2_VALIDATION_REPORT.md](../history/M2_VALIDATION_REPORT.md) | All test commands and results (V1–V5) |
| [M2_KNOWN_BLOCKERS.md](../history/M2_KNOWN_BLOCKERS.md) | The exact remaining blocker and the next executable step |
| [M3_EVENT_LOOP_REPORT.md](../history/M3_EVENT_LOOP_REPORT.md) | M3 outcome: event-loop root-cause analysis, verified GetEvent heartbeat, rejected hypotheses |

## Key conclusions (short form)

1. **The HLE approach is validated by evidence.** The firmware's OS services
   are ARM `SVC` instructions (`svc #0x10000+N`) whose numbering is the export
   ordinal table of `SDKLIB.DLL` — 742 services, verified in the 20260909
   firmware image. Intercepting them from Unicorn is exactly what PrimU2 does,
   and the mechanism was reproduced in Rust on Fedora (test T-SVC-1, passing).
2. **Rust-on-Fedora is feasible today**: `unicorn-engine` 2.1.5 builds and
   executes ARM code, with two constraints (path-with-spaces breaks Unicorn's
   CMake; `-latomic` needed on this toolchain).
3. **PrimU2 implements only 85/742 services (11.5%)** and hard-codes a
   Windows-only UI/bridge layer; a Rust reimplementation of the architecture is
   preferred over porting PrimU2 (GPL-2.0 also constrains code reuse).
4. **A `.hpprgm` "compiled block" is not executable bytecode** — it is a
   symbol-table cache of pre-materialized constants that the calculator
   rebuilds from source. Therefore "run HP's own PPL compiler" means executing
   firmware's compile-from-source path inside the emulated environment, not
   extracting a standalone compiler.
5. **Recommended Phase 2 milestone**: headless Rust emulator core that boots
   `armfir.elf` under Unicorn with the SVC dispatch layer, a virtual FAT16
   disk, and a scripted input/display interface — no GUI.

## macOS (Apple Silicon)

Setup is the same as on Linux; see [Original firmware](../guide/firmware.md#macos-notes).

**Slice accounting.** The emulator runs the guest in bounded slices. Unicorn's
own bound (`uc_emu_start` with an instruction count) calls a hook on every
instruction, and on Apple Silicon Unicorn 2.1.5 wraps each hook call in the
thread's JIT write-protection switch. Measured on an M1 Pro, that left about
18 million guest instructions per second and 95% of CPU time in the hook
path. The firmware's animated first-run screen then never goes idle, and a
boot from factory resources fails with:

```text
boot event loop was not ready within 60s (display located, pump idle true,
main waits 0, pump entries 236, timer deliveries 235)
```

On Apple Silicon the emulator therefore bounds a slice with one hook per
translated block (`crates/prime-emulator/src/slice.rs`). A slice ends at the
first block boundary at or after its budget, and its instruction count stays
exact: the per-block counts were checked against Unicorn's own per-instruction
count over 25 million blocks of a real firmware boot. Slices shorter than
1,024 instructions (single steps) still use Unicorn's count and end on the
exact instruction. Other platforms keep Unicorn's count throughout.
`PRIME_EMULATOR_SLICE_ACCOUNTING=block` or `=instruction` selects either on
any platform; with real firmware, block accounting has only been run on
macOS.

A longer slice can therefore run up to one block (at most 512 instructions) past its
budget: the run loop's slices of 10,000 to 200,000 instructions, including
those of owners restored from a live image. The extra instructions are
counted, and the slice still ends between two instructions, where an
execution image can be taken. `crates/prime-emulator/tests/slice_restore.rs`
checks under both accountings, on every platform, that an image saved after
such a slice continues in a fresh owner exactly as single-stepping does. The
synthetic snapshot engines do not use block accounting; they keep Unicorn's
exact count.

A busy PPL loop ran at about 30 million guest instructions per second with
block accounting and about 7 million with Unicorn's count (M1 Pro).

**Verified on 2026-12-07** (macOS 27.2, M1 Pro, firmware 2.4.2 of 2026-09-09,
bundled Unicorn 2.1.5):

- `ppl doctor --engine firmware` passes; `ppl run` gives the same printed
  output as the native engine for `examples/HELLO.ppl`, and 49 for
  `examples/SQUARE.ppl --entry SQUARE --args '[7]'` on both engines.
- `ppl diag-parity capture` with `--engine session` and `--engine direct`
  gives the stored Linux result for all 75 corpus cases.
- A timeout (`--max-time 0.25`, exit 4) and Ctrl-C (exit 130) each leave no
  `prime-emulator` process; the helper runs in its own process group.
- The G1 Firmware engine in `ppl calc` boots to Home, takes keys, and leaves
  no helper when the window closes.
- With the `PRIME_TEST_*` variables set, the `prime-emulator` test suite
  (`--release`, `--test-threads=1`) gives 480 passed and 3 ignored, and the
  `ppl-cli` suites `firmware_direct_check` and `firmware_engines` give 6
  passed. The ignored tests are one timing measurement and the two
  file-compatibility tests that need `PRIME_FILE_COMPAT_OUT`.
