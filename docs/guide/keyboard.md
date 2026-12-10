# Keyboard and typing

Use your PC keyboard as the calculator's keypad. One key map works in both
engines, in the IDE and in the calculator window. In G1 Firmware mode you can
also type and paste whole expressions.

## PC keyboard

The same keys work in Native and G1 Firmware mode, in the IDE dock and in
the calculator window. **Mod** is ⌃ Control on macOS and Alt on Linux and
Windows; ⌘/Ctrl remain application commands.

| Calculator key | PC key | Calculator key | PC key |
|---|---|---|---|
| Apps | Mod+A or F1 | Toolbox | Mod+B |
| Symb | Mod+S or F2 | Templates | Mod+U |
| Help | Mod+/ or F3 | x t θ n | Mod+X |
| Home | Mod+H, Home or F4 | a b/c | Mod+F |
| Plot | Mod+P, PgUp or F5 | SIN, COS, TAN | Mod+I, Mod+O, Mod+T |
| View | Mod+V or F6 | LN, LOG | Mod+L, Mod+G |
| CAS | Mod+C or F7 | xʸ | `^`, Mod+W or F11 |
| Num | Mod+N, PgDn or F8 | x² | Mod+Q |
| Menu | Mod+M, End or F9 | +/- | Mod+Z |
| Vars | Mod+R | EEX | Mod+E |
| Esc | Esc | Del | Backspace or Delete |
| Enter | Return | On | Mod+Return or F12 |
| Alpha | Tab | Shift | Shift+Tab |

Digits, letters, operators, `(`, `,`, `.` and Space are typed as text.
Mod+Shift+key presses calculator Shift and then the key, for example
Mod+Shift+H for Settings. Desktop Shift with a named key (arrows, Home, Esc)
does the same, except in the Native Home entry line, where Shift with the
arrows, Home or End selects text. The Shift, Control and Alt keys alone never
press a calculator key. A key is released on the calculator when its PC key
is released, even if the modifiers changed while it was held.

In Native mode with the IDE dock, F5, F7, F9 and the other debugger keys stay
IDE commands while the editor has focus; F5 always runs the program, so use
Mod+P or PgUp for Plot there.

To see the bindings on the calculator, hold Mod for a moment while the
calculator has the keyboard, or turn on Appearance ▸ Show PC keys on
calculator keys. Hovering over a key lists all of its PC keys.

## Typing and pasting in G1 Firmware mode

The calculator uses different Alpha case defaults in Home and CAS. The
firmware program editor also inserts paired parentheses rather than a single
literal character. Desktop typing therefore goes through the same key
presses you would make on the calculator, and the emulator reads the
firmware's Shift/Alpha indicator between them. It never writes text into the
calculator's memory or guesses the current mode.

- Type letters normally, including mixed case. Desktop Shift controls the
  typed character; it does not independently latch calculator Shift.
- Ctrl+V pastes one expression, up to 2048 characters. A complete packet is
  checked before any of its characters are queued. Unsupported characters,
  multiline text, and pasted `^` expressions are rejected with an explanation.
- Paste multiline PPL source into the IDE editor and use Import or Run.
- `(`, `[` and `{` open the firmware's paired template. A matching desktop
  closing delimiter moves Right out of the pair. An unmatched closing
  delimiter is refused; use Right to leave a pair already on the calculator.
- `^` or F11 intentionally enters the physical power template. Use Right to
  leave the exponent. Paste rejects `^` because a linear expression such as
  `2^3+4` would otherwise enter `2^(3+4)` in a template editor.
- Tab sends physical Alpha. Shift+Tab sends physical calculator Shift. The
  virtual keypad retains its physical calculator semantics. Shift with a
  navigation/function key still sends a calculator Shift shortcut.
- Escape cancels queued typing. Window/calculator focus loss clears queued
  input and releases delivered keys. Held arrows and Backspace retain the
  session's consumption-paced repetition.

Desktop Ctrl is no longer automatically sent as Alpha, so clipboard commands
do not change calculator case. Calculator keys without a character of their
own use the chord modifier described under [PC keyboard](#pc-keyboard). Copying the firmware's selection into the
system clipboard is not implemented. Calculator Copy/Paste remain available
through the virtual Shift+View/Shift+Menu keys.

## How desktop typing works

These notes are for contributors.

### Implementation and safety boundaries

`ppl-engine/src/session.rs` protocol version 4 carries atomic `Text` packets
with a paste flag. `prime-emulator/src/session/typing.rs` validates and queues
characters, observes a 34 × 8 pixel status region under the guest snapshot
gate, and sends normal down/up key transitions only after preceding events
were consumed. `ppl-gui/src/app_firmware.rs` coalesces adjacent desktop text
and routes paste through that protocol; it never floods the transport with
one command per generated key. The ordinary physical-key route stays intact.

The observer recognises the captured neutral, one-shot upper/lower Alpha,
locked uppercase Alpha, and Shift indicators. Unknown screens/indicators
stop typing with an actionable status message. A firmware screen without
these indicators, including a program's custom graphics/input UI, is not
claimed to support desktop text. Use the physical keypad there. Modal and
catalog search behavior beyond the observed indicator mapping has not been
exhaustively verified.

Typing changes the physical Shift/Alpha latches as needed; the observed
firmware state remains authoritative. Existing Alpha lock works without
silently inverting requested case. Cursor moves and touch invalidate the
record of desktop-created pairs. This is intentionally conservative when
mixing physical edits with desktop delimiters.

Prevalidation prevents partial delivery caused by unsupported clipboard
characters. It does not promise transactional rollback if the user changes
context, cancels, or the firmware stops accepting input halfway through a
valid paste. No arbitrary delay substitutes for firmware event consumption.

### Reproducible verification

Local build 15751 was used to capture status fixtures under
`crates/prime-emulator/tests/fixtures/typing/`. These are firmware-only
observations; no physical device was accessed.

Run the actual GUI scenario with an isolated profile:

```sh
tests/ide_xvfb_smoke/run_m12.sh m16_typing 180
python3 tests/ide_xvfb_smoke/assert_m16_typing.py <evidence>/m16_typing
```

The scenario compares desktop `aA` with independent physical key sequences
in Home, CAS and the firmware editor; repeats the editor test with Alpha
already locked; compares pasted parentheses and brackets with physical
controls; and verifies that rejected multiline/power paste neither types nor
executes. The pasted `(2+3)*4` was also visually inspected and evaluates to
`20`. Header masks exclude the host-driven clock. Tests of queue limits,
modifier convergence, unknown screens, cancellation state, transport batching
and unsupported text run without proprietary firmware in the Rust suites.

Validation of this increment: 65 emulator unit tests and 302 GUI unit tests
passed (2 ignored); Clippy with warnings denied and formatting passed.
The real GUI scenario passed all 10 assertions on build 15751, with evidence
under `/tmp/prime-keyboard-final-15751/m16_typing`.

A 15157 GUI run was attempted with its own supplied ELF, ROM and initialized
resources. The current live-session compiler observer refuses that build
(`unsupported firmware for compiler observation`), before any input can be
sent. Its typing behavior is therefore unverified here; no observer bypass
was introduced. The attempt's actual GUI was captured at
`/tmp/prime-keyboard-15157-startup.png`.
