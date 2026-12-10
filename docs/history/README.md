# History

Dated reports from the project's milestones, kept as a record of what was
built, measured and decided at the time. They are not maintained: later work
often changed what they describe, and some open with corrections. For current
behaviour, use the [guides](../README.md).

Reports keep their original file names. Evidence files they refer to are in
`evidence/` and `side-remediation/` beside them.

## Firmware engine

### Phase 1 research (2026-10-23)

| Report | What it covers |
|---|---|
| [Phase 1 research report](PHASE1_RESEARCH_REPORT.md) | Executive summary, tests, open questions and the recommended design |
| [Emulation architecture](EMULATION_ARCHITECTURE.md) | Designs A, B and C compared, with the proposed crate layout |
| [SVC coverage](SVC_COVERAGE.md) | PrimU2's firmware service inventory: 742 declared, 85 implemented |
| [Fedora compatibility](FEDORA_COMPATIBILITY.md) | PrimU2's Windows dependencies, Unicorn on Fedora, build constraints |
| [PPL compiler research](PPL_COMPILER_RESEARCH.md) | Whether HP's own PPL compiler can be driven, and what `.hpprgm` compiled blocks are |

### Bring-up: M2–M7 (2026-10-23 to 10-24)

| Report | What it covers |
|---|---|
| [M2 implementation](M2_IMPLEMENTATION_REPORT.md) | Headless firmware execution and the service-call ABI |
| [M2 execution trace](M2_EXECUTION_TRACE.md) | The working command, boot trace and metrics |
| [M2 service ledger](M2_SVC_IMPLEMENTATIONS.md) | Each implemented service, with live call counts |
| [M2 validation](M2_VALIDATION_REPORT.md) | Test commands V1–V5 and their results |
| [M2 known blockers](M2_KNOWN_BLOCKERS.md) | The remaining blocker (resolved in M3) |
| [M3 event loop](M3_EVENT_LOOP_REPORT.md) | The event-loop root cause and the GetEvent heartbeat |
| [M4 firmware display](M4_FIRMWARE_DISPLAY_REPORT.md) | LCD, keys to screen, the first 2+2 |
| [M5 program catalog](M5_PROGRAM_CATALOG_REPORT.md) | Program storage, the `.hpprgm` container format, import |
| [M6 firmware compiler](M6_FIRMWARE_COMPILER_REPORT.md) | Calling the firmware's PPL compiler and classifying diagnostics |
| [M7 firmware runtime](M7_FIRMWARE_RUNTIME_REPORT.md) | Running programs: arguments, output, graphics and errors |

### CLI and engines: M8–M10 (2026-10-24 to 10-27)

| Report | What it covers |
|---|---|
| [M8 unified CLI](M8_UNIFIED_CLI_REPORT.md) | One `ppl` CLI for both engines: arguments, JSON results, exit codes |
| [M9 direct compiler](M9_DIRECT_COMPILER_REPORT.md) | A direct firmware Check in about 12 ms |
| [M10 runtime parity](M10_RUNTIME_PARITY_REPORT.md) | `firmware.toml`, the default engine and `ppl show` |

### The firmware calculator in the IDE: M12–M15 (2026-10-29 to 10-30)

| Report | What it covers |
|---|---|
| [M12 full calculator](M12_FULL_CALCULATOR_REPORT.md) | G1 Firmware mode in the IDE: sessions, import, input |
| [M13 storage and power](M13_STORAGE_POWER_REPORT.md) | OFF, sleep and wake, shut down, persistence, memory reset |
| [M14 functionality](M14_FUNCTIONALITY_REPORT.md) | CAS, graphing and all 18 apps through the firmware |
| [M15 parity](M15_PARITY_REPORT.md) | The version-matched 15157 firmware and 77 recorded device results |

### Overhaul: M16–M19 (from 2026-11-02)

| Report | What it covers |
|---|---|
| [Usability, performance and parity overhaul](USABILITY_PERFORMANCE_PARITY_OVERHAUL.md) | The engineering log of the whole overhaul, with benchmarks |
| [M16 stateful parity and snapshots](M16_STATEFUL_PARITY_AND_SNAPSHOTS.md) | M16 summary |
| [M16 stateful execution](M16_STATEFUL_EXECUTION.md) | Differential-testing schema 2 |
| [M16 persistence checkpoints](M16_PERSISTENCE_CHECKPOINTS.md) | The session `checkpoint` command and retention |
| [M17 runtime fidelity and full system](M17_RUNTIME_FIDELITY_FULL_SYSTEM.md) | M17 summary |
| [M17 live inspection](M17_LIVE_INSPECTION.md) | Session `inspect` packets |
| [M17 modifier controls](M17_MODIFIER_CHECKPOINT_CONTROLS.md) | Shift and Alpha state, and the Shift-latched OFF fix |
| [M17 Native linkage](M17_NATIVE_LINKAGE.md) | Linking multi-module Native programs |
| [M17 runtime readiness](M17_RUNTIME_READINESS.md) | Boot readiness and blocked-run deadlines |
| [M17 snapshot components](M17_SNAPSHOT_COMPONENTS.md) | Heap and file-handle snapshot components |
| [M17 typed values](M17_TYPED_VALUES.md) | Firmware matrix, complex and integer layouts |
| [M18 full-system hardware foundations](M18_FULL_SYSTEM_HARDWARE_FOUNDATIONS.md) | M18 summary |
| [M18 Native debugging](M18_NATIVE_DEBUGGING.md) | Debugging linked Native programs |
| [M18 snapshot continuation](M18_SNAPSHOT_CONTINUATION.md) | Continuing a synthetic guest in a fresh process |
| [M19 boot hardware and storage](M19_BOOT_HARDWARE_AND_STORAGE.md) | M19 summary: NAND, clock, LCD and boot |
| [M19 resumable services](M19_RESUMABLE_SVC_FOUNDATIONS.md) | Reconstructable synthetic service calls |

## Native calculator

| Report | What it covers |
|---|---|
| [Native EDITMAT](NATIVE_EDITMAT_REPORT.md) | Native `EDITMAT` compared with firmware probes (2026-11-02) |
| [Side emulator remediation](side-remediation/REMEDIATION.md) | The 33 side-emulator findings and their outcomes |
| [Side emulator: CAS and firmware](SIDE_FIRMWARE_CAS_REMEDIATION.md) | Findings 27–32: the Giac helper, text, clipboard and snapshots |
| [Python-to-Rust feature parity](feature-parity.md) | The migration from the retired Python backend (2026-10-22) |

## Physical calculator

| Report | What it covers |
|---|---|
| [Live viewer quality and performance](LIVE_VIEWER_QUALITY_AND_PERFORMANCE.md) | The RGB555 colour correction and mirror performance (2026-10-25) |
| [Incremental screen mirror](INCREMENTAL_SCREEN_MIRROR.md) | The experimental incremental mirror |
| [FC04 visual verification](FC04_PHYSICAL_VISUAL_VERIFICATION.md) | FC04 probe evidence and its capability gates |
| [Remote execution](remote-execution.md) | Why unattended execution is not supported, and the mailbox experiments |
| [Remote input investigation](remote-input-investigation.md) | Early `EC` and remote-input research (2026-10-25) |

## Compatibility

| Report | What it covers |
|---|---|
| [`.hpprgm` file compatibility](hpprgm-file-compat.md) | An audit of program-file loading and import |
| [Native location parity](native-location-parity.md) | Where Native and firmware disagreed on error locations, and the fix |
| [Compatibility report: core](compat-core.md) | `ppl compare` snapshot for the core suite (2026-10-22) |
| [Compatibility report: G1 smoke](compat-g1_smoke.md) | `ppl compare` snapshot for the smoke suite (2026-10-22) |
| [Compatibility report: strings and base conversion](compat-strings_baseconv.md) | `ppl compare` snapshot, no hardware evidence |
