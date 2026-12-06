# Usability, performance and parity

Historical implementation and benchmark scope: 2026-11-02. Later changes may
supersede these boundaries; no new physical-device verification is claimed.

## Implementation decisions

- Firmware Run (`script.rs`, `session/job.rs`): consumption-paced key scripts,
  explicit loader handoff, and conservative reuse of unchanged prepared source.
  Cache eligibility checks exact source/container hashes, compiler observations
  and filesystem mutation evidence. External keyboard/touch/scripts and
  Stop/OFF invalidate it. Changed source still passes through firmware checking.
- Recovery (`recovery.rs`, `session.rs`, VFS): versioned, SHA-256 checked,
  fsynced generations after completed firmware OFF; atomic publication and a
  resumable restore journal; interrupted drives are archived, not overwritten.
  Startup baselines are labelled separately. No live CPU/RAM restoration or
  periodic OFF/ON autosave is claimed. Unsaved activity since the last OFF can
  still be lost. GUI reset/seeding now also respects the helper storage lock.
- Native INPUT: distinguish scalar list values from multiple field descriptors,
  validate initial/reset list cardinality, preserve variables on cancellation,
  expose Reset, and round-trip string/list values correctly. EVAL/STARTAPP
  explain which firmware service is required instead of claiming support.
- Allocation failure: guest malloc/calloc/realloc return null on exhaustion or
  overflow; failed realloc preserves its old allocation. Opt-in CLI
  `--heap-budget-mib` constrains allocations independently of the mapped arena.
  This is an experimental allocation budget, **not** a complete 32 MB G1 model.
- Setup: shared ARM ELF/resource validation; explicit resource paths for ROM
  and initialized data; file/directory pickers and a Validate action in Settings;
  malformed configuration no longer silently falls back to unrelated paths.

## Controlled integrated performance result

Pristine baseline `3399675` versus integrated `993b6d3`, Rust 1.96.0 release,
Intel i7-13700 / Linux 7.2.13, same local firmware 15751 and initial storage.
One sample per case, with other builds and emulator sessions idle; this is not
a statistical latency distribution. All 13 expected results/verdicts passed
on both revisions, with identical source hashes. Times are helper request to
Result, excluding IDE dispatch/rendering. The 10,160-byte successful fixture
is comment-heavy and measures source-transfer/preparation, not complex runtime
computation. Original FIREWORKS is tracked separately because of its m_info error.

| Workload | Before wall (s) | After wall (s) | Before CPU (s) | After CPU (s) |
|---|---:|---:|---:|---:|
| tiny_cold | 16.872 | 7.147 | 4.880 | 2.620 |
| tiny_repeat | 11.839 | 0.751 | 3.040 | 0.290 |
| small_math | 14.774 | 2.280 | 3.910 | 1.090 |
| medium | 17.876 | 2.858 | 7.660 | 1.220 |
| large_cold | 34.511 | 2.982 | 24.830 | 1.390 |
| large_repeat | 34.542 | 1.427 | 25.260 | 0.670 |
| edited_check | 31.330 | 1.725 | 24.210 | 0.930 |
| edited_run | 35.154 | 1.407 | 25.330 | 0.710 |
| alternate_tiny | 12.684 | 2.809 | 3.900 | 1.420 |
| syntax_error | 10.287 | 6.894 | 3.240 | 2.660 |
| after_error_tiny | 13.117 | 2.657 | 4.080 | 1.270 |
| tiny_after_restart | 18.212 | 8.032 | 6.080 | 3.340 |
| repeat_after_restart | 12.828 | 1.027 | 3.890 | 0.450 |

Edit → Check → Run combined: 66.484 → 3.132 seconds. Initial boot was
1.049 → 1.256 seconds; post-OFF boot 1.079 → 1.420 seconds. Recovery adds
validated storage snapshots at startup/OFF, not hidden background Run work.

Committed evidence: `evidence/overhaul-benchmark/{before,after}.json` and
`baseline-provenance.json`, including source/helper hashes, CPU times and stage
reports. Full disposable profiles/reports remain under
`artifacts/overhaul/benchmark-{before-339,after-integrated}` (ignored; contain
user-supplied proprietary resources). Reproduction: `scripts/emulator/BENCHMARKS.md`.

## Observed limitations at the benchmark revision


1. **Input:** verified Home/CAS/editor behavior relies on captured firmware
   status glyphs. Unknown/custom screens fail closed. Lowercase Alpha lock,
   exhaustive catalog/dialog entry, arbitrary selection-to-system clipboard,
   multiline firmware-editor paste and linear-to-template power conversion
   need further context/selection observations. Multiline PPL belongs in the
   IDE source editor; unsafe clipboard input is explicitly rejected. Do not
   enable these paths by guessing key sequences.
2. **Performance:** first-session loader preparation still costs about 7–8 s;
   syntax rejection can require the older catalog/direct diagnostic fallback.
   Investigate validated loader-state reuse across restart and invalid-source
   diagnostics after catalog growth, retaining exact source/context evidence.
   Rebenchmark computationally complex large programs separately from the
   comment-heavy transfer fixture, and collect repeated timing distributions.
3. **Recovery:** only startup storage baselines and completed OFF generations
   are recoverable. Unsaved activity since OFF can be lost; no periodic autosave
   or live CPU/RAM restoration is claimed. Guest threads use host thread,
   mutex/condition-variable, guest-call and file-handle state; restoring RAM and
   Unicorn registers alone would be inconsistent. Periodic forced OFF also
   needs a validated UI context to avoid changing an unfinished edit/dialog.
   Next: model those states or prove safe save contexts, then add controlled
   autosave and storage-retention policy. Current generations are retained
   without pruning, and recovery failure preserves existing data.
4. **Native:** EVAL's CAS evaluation and STARTAPP's calculator applications
   still require Firmware mode, with explicit compatibility warnings and
   runtime diagnostics. Native EDITMAT edits fixed-size cells; structural
   menus and touch are not implemented. INPUT checkbox/radio/choose controls
   and exact firmware layout rounding remain outside verified support.
5. **Parity/memory:** new graphics/input/app/persistence results are local
   firmware comparisons. Physical G1 captures are still needed for those
   areas, touch, resource limits and shutdown behavior. The 32 MiB option is an
   allocation budget, not total physical RAM: maps, stacks and host resources
   are separate. The live IDE compiler observer currently rejects firmware
   15157; the separate catalog-driven historical replay works. Extend that
   observer only with version-matched evidence; never bypass its guard.
6. **Setup/platforms:** resource pickers, validation, saved configuration and
   actionable unavailable/helper-version errors are implemented. Firmware mode
   remains Linux-only and requires user-supplied resources. Automatic packaging,
   OS dependency installation and other-platform firmware ports are not claimed.
   Build/install matching `ppl` and `prime-emulator` binaries: desktop Text uses
   session protocol **4**, and older helpers are rejected with an explanation.

These boundaries are not represented as full hardware equivalence or complete
implementation of every HP service. The completed changes deliver a practical
faster edit/check/run path while retaining explicit Native/Firmware distinctions.
