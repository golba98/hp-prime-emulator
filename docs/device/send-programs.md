# Send programs

Put a program from your desktop onto a connected HP Prime. The IDE does it in
one click; the `ppl device send` command does the same from a terminal. Either
way, a program is only ever created: an existing program is never overwritten
without your explicit confirmation, and every upload is verified by reading it
back.

## From the IDE

Connect the calculator over USB. The status bar shows **Calculator ready** once
it is detected. Click **Send to calculator** (Ctrl+Shift+U):

1. The program is saved and checked. Errors stop the send and open the
   Problems panel.
2. The first time, you confirm the program's name on the calculator. The IDE
   remembers it for that file.
3. A new name is created on the calculator and verified by reading it back.
4. If the name already exists, the IDE backs up the calculator's copy and asks
   before replacing it. The replacement runs only after you click **Replace**,
   and editing the source cancels it.

Features the emulator can't test are listed before sending. The Explorer's
**On Calculator** section lists the calculator's programs (the list may be
incomplete) and can open a copy of one in a new tab. To compare the result,
start the program on the calculator yourself and use **Compare screens** (see
[The desktop IDE](../guide/ide.md#compare-with-your-calculator)); the IDE never
presses calculator keys.

## Current limits

- **Calculators:** G1 `03f0:1541` with firmware build 15157 (boot
  `V0.050.640`) is the reference. G2 `03f0:2441` with build 14538 (boot
  `V2.060.650`) is accepted on contributor-reported evidence. Other firmware is
  refused.
- **Size:** at most 15,928 bytes of UTF-16 source (about 7,960 characters).
  Larger programs are refused before USB is opened. Shorten the source, for
  example by removing comments and indentation.
- **No automatic retry.** An upload whose read-back is inconclusive blocks
  another create or deletion of that name until it is resolved.
- Physical Check and Run are not supported.

[Transfer limits and replacement](transfer-limits.md) explains each rule and the
explicit `ppl device replace` workflow.

## From the command line

Works on a calculator with **no** preinstalled `ZZT_*` object. `ZZT_CTRL` is not
needed; `--control type:name` is an optional extra probe and a missing control is
not an error. (`device run`, `cleanup` and `delete` still use a control by design.)

```bash
# ordinary program under its real name
ppl device --trace out.trace send FIREWORKS FIREWORKS.hpprgm
# disposable test program (tool-owned, cleanable)
echo ZZT_MYPROG | ppl device --trace out.trace send ZZT_MYPROG prog.hpprgm
```

## Naming policy
| Kind | Name | Companion object | Recorded as |
|---|---|---|---|
| **User program** (any name not starting with `ZZT_`) | `[A-Za-z0-9_]`, 1-16 chars, starts with a letter, case preserved. Refused: single letters and letter+digit names (`A`, `L1`, `G0`), PPL keywords and `Ans`/`Home`/`Theta` (`validate_program_name`) | none | audit line only in `transfer-attempts.jsonl` (device fingerprint, SHA-256, size). **No** ownership receipt, ledger entry or manifest, so `cleanup` and `delete` never target it |
| **Test object** (`ZZT_` prefix, any case) | `ZZT_` + `[A-Za-z0-9_]`, at most 16 chars (`validate_test_name`) | result note `NAME`+`R` | ownership receipt, ledger, manifest (as before) |
| Notes (`--note`) | test-object rules only | n/a | as test object |

The 16-character cap is this tool's conservative limit, not a documented firmware limit.

## Wire facts (firmware 15157)
- HID reports are 64 bytes, host report `[00][seq][<=63 bytes]`; `F7` = file, `F8` = request, `FF` = ready (reply `0x59`).
- **No write acknowledgement exists.** Only an `F8` read-back that returns an `F7` with the same name, type, valid CRC and equal text proves an install.
- An absent object, a busy calculator and a late reply all look the same: silence.
- Source is sent as UTF-16LE text (plain ASCII/LF `.hpprgm` files are fine; containers are decoded to text first). A 11,525-char file is 23,050 payload bytes.

## Outcome states printed by the CLI
| State | Meaning |
|---|---|
| Transfer initiated | writing started |
| Payload transmitted | all reports accepted by the HID layer (host side only) |
| Device acknowledgement | never available |
| Read-back verified | exact match; ownership + ledger written; exit 0 |
| Read-back differs | object exists but text differs; exit 5 |
| INDETERMINATE | no/failed read-back; **not retried**; line appended to `tests/compat/runs/transfer-attempts.jsonl` (never the ownership ledger); exit 5 |

## Preflight (clean device)
`FF` must answer twice, and the target must stay silent twice while the device is responsive. Existing names are refused, never overwritten, renamed or numbered. A silent or unresponsive device never counts as proof of absence (the upload is aborted as inconclusive).
- Test objects: the program and its result note (`NAME`+`R`) are both checked.
- User programs: only the program is checked, plus its all-upper-case and all-lower-case variants (so `Fireworks` cannot shadow an existing `FIREWORKS`). That is about 8 s per probe, two rounds, i.e. roughly 32-64 s. Other mixed-case spellings cannot be enumerated and are not probed; the wire protocol treats names as case-sensitive.

## Read-back and timeouts
Read-back sends **one** `F8` and listens 20 s (`READBACK_TIMEOUT`). The earlier loop re-sent `F8` every 2 s and drained the queue each time, which can discard a reply already in flight. Reply streams are capped per report (2 s), not by a short overall deadline.

## Safe retry policy
Never resend an indeterminate upload under a new name. Check the Program Catalog or run `ppl device get program NAME` later (read-only). Only silence from a *responsive* device (FF=0x59) is weak evidence of absence.

## Trace
`--trace FILE` writes a bounded table (op, endpoint, requested/actual bytes, status, command/response id, timeout stage, elapsed). No payload bytes are logged. Off by default.

## How the size limit was found
This G1 (fw 15157) **silently drops any program upload above about 16 KB** of UTF-16 payload. There is no error, no reply and no stored object. `MAX_PROGRAM_PAYLOAD` (15,928 B) is the largest size verified; `send` refuses larger payloads before the confirmation prompt and before USB is opened (and `send_new_program` re-checks before the `F7`). The cause (255-report sequence wrap or a firmware cap) is undetermined: sending 0xFF in the sequence and pacing writes did not help. Workaround: shorten the source, for example strip comments and indentation. `artifacts/device-upload/BSTVisualizer.min.hpprgm` (6,141 chars, 12,282 B) does exactly that and renders identically in the emulator.

### Evidence log (2026-10-24, G1 fw 15157, no ZZT_CTRL on device)
| Upload | Payload | Result |
|---|---|---|
| ZZT_PAD15 | 14,840 B | read-back verified |
| ZZT_PAD159 | 15,926 B | read-back verified |
| ZZT_PAD16 | 16,284 B | dropped (no reply, `get` silent) |
| ZZT_PAD17 | ~18 KB | dropped |
| ZZT_PAD20 / PAD20B (0xFF in seq) / PAD20C (5 ms pacing) | 21,080 B | dropped |
| ZZT_BSTVIS2 (full artifact), twice | 23,050 B | dropped (Spreadsheet app, then Program Catalog) |
| **ZZT_BSTVIS2 (minified artifact)** | 12,282 B | **read-back verified, exact match, CRC valid** |

Also: `ZZT_BSTVIS` (older 6,204-char BST) is present; `ZZT_BSTV2`/`ZZT_BSTV3` are absent. Attempts that did not verify are in `tests/compat/runs/transfer-attempts.jsonl`. Test objects `ZZT_PAD15` and `ZZT_PAD159` remain on the calculator (harmless, tool-owned; remove with `ppl device delete`).
