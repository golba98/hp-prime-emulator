# Debugging

How to find out what went wrong: in the emulator itself, in a PPL program
running on it, in the firmware helper or in a test. It also shows how to
collect what a bug report needs. Everything here is local: nothing is sent
anywhere, and none of it opens a USB calculator.

## Report a bug

```bash
ppl --version                  # version, commit, build profile, target, rustc
ppl doctor --bug-report        # a Markdown block to paste into an issue
```

`ppl --version` and `prime-emulator --version` name the commit they were built
from, for example `0.2.0 (6f04f32, release, aarch64-apple-darwin, rustc 1.100.1)`.
`ppl` adds `-dirty` when tracked files had uncommitted changes as it was
built. The helper names the commit only, because following edits would rebuild
its large library after every change; `ppl doctor` compares the helper's age
with its sources instead.

`ppl doctor --bug-report` prints the builds, the platform, every doctor check
and the log and crash-report folders, with your home folder shown as `~`. In
the IDE, **Help → Diagnostics… → Copy debug info** copies the same block.
JSON reports from `ppl run --json`, `ppl differential` and `ppl parity` carry
the same build identity in a `tool` field.

## Logs

Every process logs warnings and errors to stderr, and never to stdout: the
firmware helper's stdout carries its session protocol, and `--json` output must
stay parseable. One variable turns on more:

```bash
PPL_LOG=debug ppl run examples/HELLO.ppl --engine firmware --json
PPL_LOG=ppl_engine::live=debug,prime_emulator::session=debug ppl calc
```

A bare level such as `PPL_LOG=debug` applies to this project's crates and keeps
other libraries at `warn`. Anything else is read as
[`tracing` filter directives](https://docs.rs/tracing-subscriber/latest/tracing_subscriber/filter/struct.EnvFilter.html),
by module prefix. `RUST_LOG` is used when `PPL_LOG` is unset.

| Target | What it logs |
|---|---|
| `ppl` | The CLI, for example where a runtime error was raised in the emulator's source |
| `ppl_engine::firmware` | Helper start (pid, arguments), stop and its reason; a helper older than its sources |
| `ppl_engine::live` | Firmware session start-up, each command and its timing, and how a session ended |
| `ppl_engine::helper` | The helper's own stderr, line by line, as it arrives |
| `ppl_engine::native` | Native compile and run times, steps |
| `prime_emulator::session` | Each command the helper receives (written to the helper's stderr) |
| `prime_emulator::fault` | Guest faults, with registers and recent PCs |
| `ppl_gui` | The IDE: engine choice, firmware sessions, automation steps |
| `ppl_cas` | The CAS helper: start, exit and timeouts |

`ppl gui`, `ppl calc` and `ppl show` also write an `info`-level log file,
`logs/ppl-gui-<time>-<pid>.log`, keeping the ten newest. `PPL_LOG_FILE=FILE`
adds a log file to any process.

Logs and crash reports live in one folder per user, which `ppl doctor` prints:

| Platform | Folder |
|---|---|
| macOS | `~/Library/Logs/hp-prime-emulator` (Console.app lists it) |
| Linux | `$XDG_STATE_HOME/hp-prime-emulator`, else `~/.local/state/hp-prime-emulator` |
| Windows | `%LOCALAPPDATA%\hp-prime-emulator` |

`PPL_DIAG_DIR=DIR` uses another folder.

## Crash reports

When `ppl` or the helper panics, it writes `crashes/<process>-<time>-<pid>.txt`
and prints its path. The report has the build, platform, thread, panic message
and location, a backtrace, the most recent log lines, and from the IDE the
engine, firmware-session state, presentation, open file name and automation
step. A process writes at most five reports. The IDE names the newest crash
report it has not mentioned yet when it next starts.

A panic caught inside the IDE, such as in a Native run or a background check,
keeps its message and location in the error it shows.

## Native programs

### See each stage

```bash
ppl check prog.ppl --dump tokens,ast,bytecode
ppl run prog.ppl --engine native --dump bytecode
```

`--dump` prints the lexer's tokens with their positions, the parsed syntax
tree, or the compiled bytecode annotated with each instruction's `line:col`,
the constant table and the globals. Tokens and the tree print even when the
program does not compile. With `--json`, the dumps go into the report's
`backend.dumps`. `--dump-bytecode` still works.

### Trace a run

```bash
ppl run prog.ppl --engine native --trace
ppl run prog.ppl --engine native --trace=calls,builtins --trace-file trace.txt
```

`--trace` records every statement, call, return, built-in call and error.
`--trace=statements,calls,builtins` chooses. Each line shows the step count,
the call depth, the function and its `line:col`:

```text
        8   1  MAIN 9:3  statement
       12   2    SQUARE 3:3  call
       17   2    SQUARE 3:3  return 9
       18   1  MAIN 9:9  builtin ABS(9)
       21   1  MAIN 10:3  statement
       24   1  MAIN 10:10  error Error: Invalid dimension (index 5 is outside 1..2) (raised at crates/ppl-vm/src/collections.rs:22:5)
```

The trace goes to stderr, or to `--trace-file`. It stops after
`--trace-limit` lines (default one million; 0 means no limit). Errors are always
recorded. `--dump` and `--trace` are Native-only.

### Runtime errors

A runtime error lists every frame with its function, outermost last, including
the frames outside an `EXPR` or a module's initialisation. The JSON report adds
`backend.rust_origin`, the place in the emulator's source that raised the
error. An error raised by a built-in's argument check is likely the program's;
one raised somewhere unexpected may be the emulator's.

### Stop at the error

`ppl debug` stops at an uncaught runtime error with every frame intact.
`bt`, `l`, `g`, `p VAR`, `up` and `down` work there; `c` or `q` ends the
session. `--numeric-version` and `--string-format-version` match `ppl run`.

### Shrink a program to a minimal reproduction

```bash
ppl reduce big.ppl --test ./still-fails.sh
ppl reduce big.ppl --timeout-s 10 --test sh -c 'ppl run "$1" 2>&1 | grep -q "Invalid dimension"' sh {}
```

`ppl reduce` deletes whole functions, declarations and statements, largest
first, then single lines, and keeps each deletion after which the test still
exits 0. The test is everything after `--test`. The candidate's path replaces
an argument `{}`, or is added at the end. The candidate keeps the original
file's name, so `ppl run` picks the same entry function. The result goes to
`big.reduced.ppl`, or `--out`. The input is only read, and a test that does not
pass on it is refused with the test's output.

## The firmware engine

### Is the helper the right build?

`ppl doctor --engine firmware` asks the helper which session protocol it
speaks and which commit it was built from, without booting the firmware:

| Check | Fails or warns when |
|---|---|
| `session_compatibility` | The helper speaks another protocol than `ppl` |
| `helper_build` | The helper was built from another commit than `ppl` |
| `helper_freshness` | (warning) The helper binary is older than its sources in this checkout |

`cargo run --bin ppl` rebuilds `ppl` but not the helper beside it, so after
changing the helper rebuild it: `cargo build --release -p prime-emulator`, or
without `--release` for a debug `ppl`. The firmware engine logs the same
warning when it starts a helper older than its sources.

### When the helper stops

If the helper exits during a session, the error names the exit code or signal,
what the session was doing, and the last lines of the helper's stderr. `ppl`
keeps the first 16 KiB and the last 256 KiB of that stderr.

In the IDE, the calculator's message includes the last lines of
`session.log`, the helper's stderr. It is in the calculator profile folder,
next to the previous two sessions' `session.1.log` and `session.2.log`.
**Help → Diagnostics…** shows that folder.

`ppl parity` saves each case's `helper-stderr.log` beside its screens, retries
included. `ppl differential --artifacts DIR` writes `expected`, `actual` and
`diff` PNGs for each image mismatch: differing pixels are magenta, the rest is
dimmed.

### Trace switches

| Variable | Effect |
|---|---|
| `PRIME_SESSION_TRACE=FILE` | The helper writes the OS service calls of a session to `FILE` as JSON lines |
| `PRIME_SESSION_TRACE_CODE=1` | Keeps a ring of recently executed PCs, so a guest fault report lists them. Slows the guest considerably |
| `PRIME_CHECKPOINT_TRACE=1` | Logs when a persistence checkpoint is admitted, to stderr |
| `PRIME_PROBE_PCS=0xADDR,…` | Logs the argument registers, LR and SP each time one of these addresses executes. For reverse engineering |
| `PPL_PARITY_TRACE=1` | `ppl parity` reports each blink phase it sees |
| `PPL_IDE_INPUT_TRACE=FILE` | The IDE appends host input and Native-run records to `FILE` as JSON lines |

### Inspect a session outside the emulator

```bash
python3 scripts/emulator/inspect_session.py \
  --helper ../.cache/prime-emulator-target-compact/release/prime-emulator \
  --firmware PATH/armfir.elf --initial-data PATH/initialized-storage \
  --stderr-out helper-stderr.log
```

The script boots a disposable session from a temporary copy of the initialized
storage, runs the live inspection and prints one JSON report. The report
includes the parent's readiness check (`readiness_check`) and the helper's
identity. A helper that speaks another protocol is refused before boot. On
failure the report carries the last 40 lines of the helper's stderr.

## The IDE

**Help → Diagnostics…** shows the build and the files that matter, each with
*Open folder*: the log file, crash reports, window state (`app.ron`), the
layout, the Native and firmware calculator profiles, and `session.log`. It
also shows the engine and firmware-session state, the last helper error,
recent log lines and the end of the Native trace.

### Automation

`PPL_IDE_AUTOMATION=script.json` drives the real IDE
([format](https://github.com/golba98/hp-prime-emulator/blob/main/tests/ide_xvfb_smoke/README.md)):

- A script that cannot be read, or has an unknown step or key, exits with
  code 2 instead of opening an ordinary IDE.
- `"strict": true` in the script, or `PPL_IDE_AUTOMATION_STRICT=1`, stops at
  the first wait that times out, with exit code 1. The failure records the
  step, what it waited for, how long, and how long the window was unfocused,
  because automation pauses while the window is unfocused. A screenshot is
  saved as `<dump>.timeout-<step>.png`.
- The dump includes the build and the last log lines. The `open_diagnostics`
  step opens the Diagnostics window.

On macOS, eframe keeps window and panel state in your own preferences.
`PPL_APP_STATE_DIR=DIR` keeps it in `DIR` instead. Use it with a scratch
`HOME` and `PPL_IDE_NO_DEVICE=1` for automation;
`scripts/cloud/check.sh` and the IDE smoke scripts already do.

## Tests

| Variable | Effect |
|---|---|
| `PPL_TEST_SKIP_LOG=FILE` | Each test that skips, for example without firmware, appends `SKIP <test> (<file:line>): <reason>` |
| `PPL_TEST_ARTIFACTS_DIR=DIR` | Where failing pixel tests save `expected.png`, `actual.png` and `diff.png` (default: `ppl-test-artifacts` in the temporary folder) |
| `PPL_TEST_TIME_SCALE=N` | Multiplies the tests' wall-clock bounds, for slow or busy machines |

A skipped test prints why, and is not evidence that the firmware ran. CI
lists every skip in the job summary, and uploads a `test-evidence-<os>`
artifact (pictures, the skip log and crash reports) when a job fails.

## A native debugger

`cargo build --profile dev-full` keeps full debug information for every crate,
for `lldb` or `gdb`. The firmware helper is a separate process: `ppl` logs its
pid at `PPL_LOG=ppl_engine=debug`, and the debugger can attach to it with
`lldb -p PID`.
