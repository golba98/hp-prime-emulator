# Screen parity

The Native PPL calculator is a reimplementation. The G1 Firmware engine runs
HP's own firmware. This page describes how the two are compared screen by
screen, which key sequences are equal today, and which are known to differ.

The reference is the **local G1 firmware** (2.4.2), run by this project's
firmware engine. It is not evidence from a physical calculator. No physical
calculator was compared for this page.

## The tool

```bash
ppl parity run                         # every case in tests/parity
ppl parity run tests/parity/home-add.toml --out artifacts/parity/try
ppl parity run --jobs 4                # four cases at the same time
```

`ppl parity run` starts both calculators from fresh storage, presses the same
keys on each, and compares the two 320x240 screens after every step.

- **Exact comparison.** A step passes only when every compared pixel is equal.
- **Mask.** Two rectangles are ignored, because they follow the host's time
  and power: the clock (x 280–310, y 0–8) and the battery (x 311–319, y 0–17).
  Nothing else is masked. The angle sign between them is compared.
- **Blinking cursor.** The firmware screen is captured in each blink phase.
  The Native screen must equal one of them. The capture ends as soon as one
  phase does.
- **Attempts.** The firmware's screen is not the same on every run of the
  same keys. In 3 of 13 runs of `esc-on-home` it differed from the other ten.
  The one run that was examined showed, after Esc emptied the line, a caret
  left drawn that did not blink, where the other runs showed none. All three
  happened while the whole suite was running; the cause was not found. Native
  never draws a caret on an empty line. So a match case that differs is run
  again, up to three times, and passes if one run is exact. The output names
  each attempt that differed and keeps its frames in `<case>.attempt-N`, and
  `summary.json` records the number of attempts.
- **Pages without pixels.** Some Native pages are drawn with desktop widgets
  and have no 320x240 buffer. A step on such a page is reported as
  `not comparable`, and counts as a difference.
- **Isolation.** A run creates one scratch directory (`--out`, default
  `artifacts/parity/<time>`). `HOME`, `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and
  both calculator profiles point into it. The run refuses to start if that
  directory lies inside a real profile.
- **Requirements.** The G1 firmware must be configured
  (`ppl doctor --engine firmware`). The firmware engine needs Linux or macOS.
  The firmware is HP's and is not part of this repository.

Each run writes `NN-step.native.png`, `NN-step.firmware.png`, a
`NN-step.diff.png` for a step that differs, and `summary.json`.

### Cases

A case is a TOML file in `tests/parity`:

```toml
name = "home-add"
steps = ["2", "+", "3", "ENTER"]
```

The steps are:

| Step | What it does |
|---|---|
| `ENTER`, `SHIFT`, `UP`, `SYMB`, `7`, `+` and so on | Presses that key |
| `F1` to `F6` | Touches that menu key |
| `TOUCH:x,y` | Touches the screen at a position |
| `SWIPE:x,y>x,y` | Drags from one position to another |
| `HOLD:key,ms` | Holds a key down |
| `TYPE:text` | Types letters and digits with the Alpha key |
| `RUN:NAME` | Types `NAME` at Home and presses Enter |
| `WAIT:ms` | Lets time pass |

A case can store programs on both calculators before the first step. The
source is written in the case or read from a file beside it:

```toml
name = "program-hello"
steps = ["RUN:HELLO"]

[[program]]
name = "HELLO"
source = "EXPORT HELLO() BEGIN RETURN 42; END;"
```

The firmware stores the program itself, with `Programs("HELLO"):=`, on a
separate calculator whose storage is then copied. Its compiled form is kept in
the system's temporary directory for the next run.

A case is either a match or a known gap:

- `expect = "match"` (the default): every step must be exact.
- `expect = "gap"` with a `reason`: the case must still differ. When a gap
  starts to match, the run fails, so the case is turned into a match.

Gap files are named `gap-*.toml`.

### Tests

The harness's own logic (case files, mask, comparison, isolation) is tested
without firmware, on every platform. The pixel cases need the firmware:

```bash
PRIME_TEST_UI_PARITY=1 cargo test --release -p ppl-cli --test ui_parity
```

## Sequences that are equal

Each of these is exact at every step.

| Case | What it covers |
|---|---|
| `home-add` | Empty Home, typing `2+3`, Enter |
| `home-history` | Three entries, moving the selection with Up and Down, copying with Enter |
| `home-history-keys` | Left and Right on a selected item, Down past the last item, Esc, deleting an expression and a result |
| `home-empty-line` | No caret on an empty line; Del, Esc, Left and Right on it |
| `home-digit-grouping` | Digit grouping in the expression and the result |
| `home-long-line` | A line longer than the screen, typed to its end |
| `shift-alpha` | Shift, Alpha, alpha lock, lower case, Shift then Alpha, Esc, typed letters |
| `esc-on-home` | Esc and ON on an empty and a typed line, Shift then Esc, Home |
| `cas-home` | Switching Home to CAS and back |
| `program-hello` | Running a stored program from Home that returns a value |

## Known gaps

Each of these differs today. The reason is the one stored in the case.

| Case | Difference |
|---|---|
| `gap-home-save-work` | The Home menu's Save key opens the G1's Save Work form. Native has no such form; the key does nothing. |
| `gap-home-fraction-entry` | The divide key builds a stacked fraction in the G1's entry line, and the history row puts the result on its bottom line. Native keeps `1/3` on one line and places the result at the top of the row. |
| `gap-home-wide-history` | An expression wider than the screen is cut with an arrow at the right edge on the G1. Native lays the two lines out differently. |
| `gap-error-box-sign` | A Home error. The message box, its text, the OK key and the keys that close it match. The round error sign is HP's artwork, so Native draws its own. |
| `gap-program-catalog` | Shift 1 opens the G1's Program Catalog. Native shows its own Programs page, drawn with desktop widgets. |
| `gap-toolbox-menu` | Toolbox opens the G1's Math menu as a numbered pop-up. Native draws its Toolbox with desktop widgets. |
| `gap-vars-menu` | Vars opens the G1's Home Vars pop-up. Native draws its Variables page with desktop widgets. |
| `gap-characters` | Shift Vars opens the G1's Characters table. Native draws its own with desktop widgets. |
| `gap-menu-key` | Menu at Home opens the G1's pop-up (Get from Home, Get from CAS, Messages). Native opens its Toolbox. |
| `gap-application-library` | The G1 lists a different set of applications in a different order, with Save, Reset, Sort and Start. |
| `gap-function-symbolic` | Titles, fields and menu match. The selected row and the scroll bar are shaded differently. |
| `gap-function-plot-empty` | With no function checked, the G1 shows `No functions checked`. Native shows no message and draws its plot with desktop widgets. |
| `gap-function-numeric` | The G1 fills the X column and shades the empty table. Native lays the table out differently. |
| `gap-program-end` | When a program that drew on the screen ends, the G1 shows Home at once, with the call and its result in the history. Native keeps the program's last screen until Esc or ON. |
| `gap-home-settings` | Shift Home opens the G1's Home Settings form. Native draws its settings with desktop widgets. |
| `gap-view-help-template` | View, Help and Template open G1 pop-ups and pages that Native draws with desktop widgets. |

## Not covered yet

No case covers the following yet, so nothing is claimed about them:

- **Most of running a program.** Cases can store and run programs, but none
  yet covers the Program Catalog's Run and Debug, the `INPUT`, `CHOOSE` and
  `MSGBOX` dialogs, or Esc and ON during a program.
- **CAS results.** Native CAS needs the optional `giac` helper
  (`PPL_CAS_HELPER`). Only the CAS Home screen itself is compared.
- **Settings other than the defaults.** Both calculators start from factory
  settings: radians, standard number format, medium font. The degree and
  gradian angle signs have not been captured, so Native draws no angle sign
  in those modes.
- **The physical calculator.** The firmware build on a physical G1 can differ
  from the local firmware. No physical screen has been compared.

## IDE behaviour still on the Native calculator

These are not pixel differences on one screen. They are places where the
Native calculator's keys or screen still serve the IDE instead of following
the G1. They are open.

- **Programs list.** The Native calculator has a list of the IDE's open editor
  tabs and installed programs, drawn on the calculator screen. The G1 has the
  Program Catalog instead.
- **After a program run.** The finished screen waits, and Esc or ON returns
  to the view the IDE started the program from. The G1 returns to Home at
  once, with the call and its result in the history (`gap-program-end`).
- **Program errors.** A program that fails shows a separate error screen
  with the text `Esc: return`. A Home error already uses the G1's message
  box; a program error does not yet.
- **Stop.** Shift+F5 stops a running program while the calculator has the
  keyboard, and plain F5 never acts as the Plot key.
- **Desktop editing on the Home line.** Select all, undo, redo, cut, copy and
  paste shortcuts edit the Home line. The G1 has no such keys.
- **Keys disabled by context.** After a run, some on-screen keys are disabled.
  Every key of a G1 can always be pressed.
- **Emulator messages on the screen.** A few Native messages, such as the one
  for a missing CAS helper, are written on the calculator screen.

The firmware engine has none of these: it is the G1's own interface. The
calculator starts on it when the firmware is configured.

## What changed in Native because of these cases

- History rows are nineteen pixels apart with a thin rule between entries.
  They stay in place while the selection moves and scroll only to reveal it.
- Numbers in a history expression are digit-grouped.
- The Home menu is `Sto ▸` and `Save`. `Copy` and `Show` appear only while a
  history item is selected.
- The caret stands before the insertion point and is hidden on an empty line.
- Left and Right do nothing while a history item is selected.
- Shift and Alpha annunciators are drawn at the left of the title bar. Shift
  then Alpha keeps Shift lit. Esc leaves alpha entry.
- Every title bar shows the clock, the battery sign and the angle sign.
- CAS Home keeps the application's title and adds the small `CAS` mark.
- A Home error opens a message box over Home with OK. It adds no history
  entry, and the entry line keeps what was typed.
