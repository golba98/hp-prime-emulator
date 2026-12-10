# HP Prime G1 Firmware Emulator

The Rust emulator executes original G1 firmware under Unicorn. The current CLI
exposes genuine firmware compilation and execution alongside the independent
native Rust engine. Firmware assets are supplied locally and are not distributed.

Start with the [unified CLI report](../history/M8_UNIFIED_CLI_REPORT.md). Firmware execution
is verified on Linux and on macOS (Apple Silicon; see
[macOS](#macos-apple-silicon)). The desktop IDE offers both engines: Native PPL, and
G1 Firmware, a live original-firmware calculator ([M12](../history/M12_FULL_CALCULATOR_REPORT.md)).

## Native calculator fonts

Native mode uses Prime Sans from a locally installed G1 resource archive when
`factory_a` or `init_data` is configured in the existing firmware settings.
`PPL_PRIME_FONT_RESOURCE=/path/to/armfir.dat` selects that archive directly for
both the desktop calculator and headless Native runs. No vendor fonts are
bundled. Without configured resources, Native uses its bundled DejaVu font;
selected resources that cannot be loaded produce an explicit error.

The IDE's code and text families stay independent of the calculator fonts.
Native TEXTOUT is checked against complete original-firmware framebuffers for
all seven font codes, colored text and control characters. This does not
establish complete GUI or graphics parity. See the
[graphics and font contract](../development/native-graphics-data.md).

## Implementation milestones

| Report | Scope |
|---|---|
| [M4](../history/M4_FIRMWARE_DISPLAY_REPORT.md) | Genuine LCD, input, calculator arithmetic |
| [M5](../history/M5_PROGRAM_CATALOG_REPORT.md) | Program import, catalog, editor and persistence |
| [M6](../history/M6_FIRMWARE_COMPILER_REPORT.md) | Original PPL compiler and diagnostics |
| [M7](../history/M7_FIRMWARE_RUNTIME_REPORT.md) | Runtime, arguments, output, graphics and errors |
| [M8](../history/M8_UNIFIED_CLI_REPORT.md) | Unified CLI, source identity and managed execution |
| [M12](../history/M12_FULL_CALCULATOR_REPORT.md) | G1 Firmware calculator mode in the IDE: session lifecycle, import, input, evidence suite |
| [M15](../history/M15_PARITY_REPORT.md) | Physical-G1 parity: version-matched 15157 firmware, three-way runner, 77 recorded device results (0 mismatches on the matched build), pending device batch |
| [M14](../history/M14_FUNCTIONALITY_REPORT.md) | The firmware's CAS, graphing, all 18 apps and app computations through the UI; maths data types through the runtime |
| [M13](../history/M13_STORAGE_POWER_REPORT.md) | Storage and power: the firmware's own OFF/sleep/wake, shut down, persistence across restarts, memory reset, memory figures |

Reports record evidence and limitations at each milestone. Earlier blockers and
plans below are historical; consult later reports for their resolution. Raw guest
storage and proprietary firmware remain outside Git.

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

## Documents

| Document | Contents |
|---|---|
| [PHASE1_RESEARCH_REPORT.md](../history/PHASE1_RESEARCH_REPORT.md) | Executive summary, validation report, open questions |
| [PRIMU2_SOURCE_AUDIT.md](primu2-source-audit.md) | How PrimU2 actually works, file by file, with source evidence |
| [FIRMWARE_ARCHITECTURE.md](firmware-architecture.md) | G1 firmware structure, verified formats, memory map |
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

### Desktop setup and recovery

The calculator starts on **G1 Firmware** when it is configured and passes the
preflight (Engine: *Automatic*, the default), and falls back to Native PPL with a
notice outside the calculator's screen otherwise. To configure it, choose
**G1 Firmware** in the Engine menu, then **Configure firmware…** in the
calculator controls.
Settings can browse to the user-supplied ARM ELF, factory A directory, optional
OS ROM and initialized A/C storage, helper executable and calculator profile.
**Validate firmware resources** checks file presence and the ARM ELF header;
startup additionally validates executable/helper and firmware capabilities.
Paths are saved with the IDE configuration and apply on the next session start.
The emulator does not download or redistribute HP firmware. Native PPL remains
available from the unavailable-session controls without these resources.

Normal OFF remains the save operation. The session publishes a versioned,
checksummed storage checkpoint only after the firmware finishes OFF. On an
unclean restart it restores the last intact compatible generation and archives
interrupted storage under the profile's `.recovery` directory. A startup
baseline can recover the initial storage when no OFF checkpoint exists. Corrupt
or incompatible generations never overwrite the current storage; startup stops
if no safe generation remains. Keep these files when diagnosing recovery.

This does **not** checkpoint live CPU/RAM state or unsaved edits. Changes since
OFF may be lost. Checkpoints are currently retained without automatic pruning;
allow disk space for complete copies of calculator storage. They are recovery
copies, not a substitute for exporting important programs.

### Experimental memory budget

`prime-emulator run --heap-budget-mib 32 ...` limits guest heap allocations while
keeping the existing mapped arena. The default remains 256 MiB for development.
Allocation failure returns null to firmware and failed realloc leaves its old
block intact. The budget excludes firmware mappings, stacks and host resources;
it is **not** an assertion of physical 32 MB G1 equivalence. Use it to investigate
allocation pressure, and record the budget alongside any parity result.

### Read-only setup diagnostics

`ppl doctor --engine firmware --json` reports all missing firmware/resource
paths, platform support and helper executability using the same flag,
environment and configuration precedence as execution. The text form omits
`--json`; `--engine native` verifies Native availability independently of
optional firmware configuration. Exit status is 0 when setup checks pass and
2 when attention is required.

The IDE's **Validate firmware resources** action runs the same checks on a
worker, displays each result and resolved path, and discards results after
settings change. It does not boot firmware, create profiles, contact a
calculator, install dependencies or change resources. Helper protocol and
firmware observation capabilities are explicitly **not checked** by preflight;
the actual session negotiates those at startup. A valid ELF header is only a
header check, not a verified firmware execution result.

### macOS (Apple Silicon)

Build the CLI and the helper together; the helper must sit beside `ppl`:

```bash
cargo build --release --bin ppl --bin prime-emulator
```

This needs the Xcode Command Line Tools and CMake (Unicorn is built from its
bundled source). `scripts/emulator/prepare_factory_a.sh` also needs mtools
(`brew install mtools`). Settings are read from
`~/.config/hp-prime-emulator/firmware.toml`, as on Linux.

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
