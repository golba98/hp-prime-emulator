# Command line

Check, run and debug PPL programs from a terminal, without opening a window.
This suits scripts, tests and editors other than the IDE.

(`ppl` below is `cargo run --release --bin ppl --`; see
[Install and build](install.md#a-shorter-command).)

## Everyday commands

```bash
ppl check examples/HELLO.ppl                 # check a program without running it
ppl run examples/HELLO.ppl                   # run it and print its output
ppl run examples/FIREWORKS.hpprgm --png out.png   # save the final screen
ppl debug examples/HELLO.ppl                 # step through it in the terminal
ppl commands                                 # list built-in commands and their status
ppl --help                                   # every command
ppl run --help                               # every option of one command
```

Programs can be `.hpprgm` files or plain PPL text (`.ppl`, `.txt`). Omit the
file to read source from standard input, or pass `--code 'source'`.

## Run a program

```bash
# Choose the function to run and pass JSON arguments (prints 49)
ppl run examples/SQUARE.ppl --engine native --entry SQUARE --args '[7]' --json

# Answer INPUT and CHOOSE dialogs, and script keys for GETKEY
ppl run game.ppl --input 42 --choose 2 --keys "-1*30,4"
```

| Option | Meaning |
|---|---|
| `--entry NAME` | Function to run. By default: the exported function that matches the file name, otherwise the only exported function |
| `--args ...` | Arguments. PPL syntax (`'50, {1,2}, "s"'`) by default; a JSON array with an explicit `--engine` |
| `--input TEXT` | Value for the next `INPUT` field; `<ESC>` cancels it. Repeatable |
| `--choose N` | Choice for the next `CHOOSE` (1-based, 0 cancels). Repeatable |
| `--keys SCRIPT` | Keys for `GETKEY`, `WAIT` and `ISKEYDOWN`, for example `"-1*30,4"` or `"touch:10:20"` |
| `--print-mode screen\|terminal\|both` | Where `PRINT` output goes (default both) |
| `--png FILE` | Save the final screen |
| `--max-time SECS`, `--no-time-limit` | Wall-clock limit (default 30 s, firmware boot excluded) |
| `--angle rad\|deg\|grad`, `--seed N` | Native start-up angle mode and random seed |
| `--module NAME=PATH` | Native dependency source, repeatable |
| `--json`, `--report FILE` | One versioned JSON result on stdout, or in a file |
| `--dump tokens,ast,bytecode` | Native: print the front end's stages (also on `ppl check`) |
| `--trace[=statements,calls,builtins]` | Native: log each statement, call, return, built-in call and error; `--trace-file FILE` |

### Engines

Without `--engine`, `ppl run` and `ppl check` use the original firmware when its
files are configured and no Native-only option is given, and Native otherwise.
`PPL_ENGINE=native|firmware` or `--engine native|firmware` chooses explicitly.
The firmware engine accepts real-number arguments only. See
[Original firmware](firmware.md) for setup.

`ppl check --all-backends` reports the Native and the firmware check side by
side. `ppl show FILE` opens a program on the firmware calculator: it imports
it, runs the firmware's Check, and offers Run with keyboard and touch input.

### JSON arguments

With an explicit engine, `--args` takes a JSON array. Numbers keep their exact
spelling: `[7]` is one number, strings are strings and nested arrays are lists.
Tagged values cover every Native type, for example
`{"type":"real","value":"1e400"}`. Tags exist for `real`, `integer`, `complex`,
`matrix`, `list`, `string`, `grob` and Native-only `ppl` expressions.
`--args-format json|ppl` overrides the default convention.

### JSON results

`--json` prints exactly one document (schema version 1) with the engine, the
program and source hashes, the entry and arguments, compile and execution
status, the return value, printed output, diagnostics and runtime errors, and
timings. Return values are tagged data with decimal strings, never rounded
through binary floating point.

A function that ends without `RETURN` returns the value of its last statement
on both engines, as on the G1: what `PRINT` printed, an expression, or an
assigned value (the whole list or matrix after an element assignment). An `IF`
that takes no branch, a `WHILE` or a `LOCAL` gives 0.

## Debug in the terminal

```bash
ppl debug examples/HELLO.ppl
ppl debug game.ppl --break 12 --run      # stop at line 12
```

At the `(ppldb)` prompt:

| Command | Action |
|---|---|
| `s`, `n`, `fin` | Step into, step over, step out |
| `c` | Continue to a breakpoint or the end |
| `b [line]`, `d [line]` | Set, list or delete breakpoints |
| `l`, `g`, `p VAR` | Locals, globals, one variable |
| `bt`, `up`, `down`, `list` | Call stack and source |
| `q` | Abort |

`ppl debug` uses the Native engine and has no time limit by default. It stops
at an uncaught runtime error with every frame intact, so `bt`, `l`, `g`, `p`,
`up` and `down` still work; `c` or `q` then ends the session.

## Find what went wrong

```bash
ppl run prog.ppl --engine native --trace            # every statement, call and error
ppl check prog.ppl --dump bytecode                  # the compiled code, with line:col
ppl reduce big.ppl --test ./still-fails.sh          # shrink to a minimal reproduction
PPL_LOG=debug ppl run prog.ppl --engine firmware    # what the engine and helper do
```

`ppl reduce` deletes functions, statements and lines for as long as the test
command still exits 0, and writes `big.reduced.ppl`. [Debugging](../development/debugging.md)
covers these, the logs and crash reports, and the firmware helper.

## Check your setup

```bash
ppl doctor --engine native
ppl doctor --engine firmware --json
```

`ppl doctor` reports missing firmware files, platform support and the helper,
using the same flags, environment variables and `firmware.toml` as a run. It
checks that the helper speaks this `ppl`'s session protocol and was built from
the same commit, and warns when it is older than its sources. It never boots
firmware or opens USB, and exits with 0 when everything is ready (warnings
included) and 2 when something needs attention. It also prints where logs and
crash reports go.

`ppl doctor --bug-report` prints the same as a Markdown block for an issue,
and `ppl --version` names the commit `ppl` was built from.

## Exit codes

| Exit | Native | Firmware |
|---:|---|---|
| 0 | Success | Successful check or completed run |
| 1 | Compile or policy rejection | Genuine source rejection |
| 2 | Usage, entry or argument error | Usage error |
| 3 | Runtime error | Runtime error |
| 4 | VM limit, interruption or input exhausted | Timeout |
| 5 | I/O error | Source, container or artifact I/O |
| 6 | | Missing or ambiguous entry |
| 7 | | Invalid arguments |
| 8 | | Unsupported capability or profile |
| 9 | | Guest execution fault |
| 10 | | Emulator, protocol or infrastructure failure |
| 11–13 | | Missing firmware, resource or helper |
| 130 | Cancelled | Cancelled |

The JSON `status` field can be more specific than the exit code.

## More commands

| Command | Use |
|---|---|
| `ppl gui`, `ppl calc` | [The desktop IDE](ide.md) and [the calculator window](calculator.md) |
| `ppl reduce` | Shrink a program while a test still passes ([Debugging](../development/debugging.md#shrink-a-program-to-a-minimal-reproduction)) |
| `ppl device ...` | [A physical calculator over USB](../device/send-programs.md) |
| `ppl compare`, `ppl differential`, `ppl parity`, `ppl diag-parity`, `ppl capture`, `ppl test` | [Compatibility testing](../development/compatibility-testing.md) |
| `ppl full-system` | Research diagnostics for full-system emulation ([research](../research/full-system.md)) |
