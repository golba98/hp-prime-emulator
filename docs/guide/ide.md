# The desktop IDE

Write, check, run and debug PPL programs with the calculator right beside your
code. This page covers opening programs, the layout, running and debugging,
and comparing the emulator with a real calculator.

![The IDE with a program in the editor and the calculator beside it](../assets/ide.png)

## Open the IDE

```bash
ppl gui                              # an empty workspace
ppl gui examples/FIREWORKS.hpprgm    # open a program
ppl gui --engine native              # choose the calculator engine for this launch
```

(`ppl` is `cargo run --release --bin ppl --`; see [Install and build](install.md#a-shorter-command).)

The IDE opens `.hpprgm` program files and plain PPL text (`.ppl`, `.txt`).
**File → Open Folder…** chooses the folder the Explorer shows, and
**File → New Program** (Ctrl+N) starts a new tab.

## The workspace

| Area | What it does | Toggle |
|---|---|---|
| Program Explorer | Files in the open folder, and **On Calculator** programs when one is connected | Ctrl+B |
| Editor | Syntax highlighting, live diagnostics, Find (Ctrl+F), Replace (Ctrl+H), Go to Line (Ctrl+G), Format Source (Ctrl+Shift+F) | |
| Calculator & Keypad | The calculator, in the selected engine | Ctrl+K |
| Bottom dock | Output (Alt+1), Problems (Alt+2), Variables (Alt+3), Call Stack (Alt+4) | Ctrl+J |
| Compare Screens | The emulator and a physical calculator side by side | View menu |

**View → Layout Mode** switches between **Editor + Calculator**, **Editor
Focus** and **Expanded Calculator**. The calculator panel has its own display
modes:

- **Full Calculator** keeps the housing, screen and keypad together as the
  panel shrinks.
- **Expand** makes the keys larger.
- **Screen Only** shows just the display.
- **Detach** moves the calculator into its own borderless window; closing that
  window returns it to the panel. See [The calculator](calculator.md).

On macOS the shortcuts use ⌘ where this page says Ctrl.

## Check, run and stop

| Action | Shortcut |
|---|---|
| Check Syntax | F7 |
| Run | F5 |
| Stop | Shift+F5 |
| Restart | Ctrl+F5 |
| Configure Run… (entry function and arguments) | Program menu |

A check runs the Native analysis, plus the firmware's own Check when the
firmware is configured. Problems appear in the editor and the Problems panel.

A Native run started from the editor borrows the calculator's screen; **Back to
calculator** returns it. After the program finishes, **Esc** with the
calculator focused leaves its output and returns to the view it was started
from. While a program runs, Esc keeps its program meaning: it cancels `INPUT`
and is delivered to `GETKEY` and `WAIT`. **Shift+F5** always stops the program.

**Run, Check and Debug use Native PPL** whichever engine the calculator shows.
To use the original firmware instead, choose **Run → Run, Check and Debug on →
G1 Firmware**.

## Debug

| Action | Shortcut |
|---|---|
| Start Debugging | F9 |
| Continue | F5 |
| Step Over | F10 |
| Step Into | F11 |
| Step Out | Shift+F11 |
| Toggle Breakpoint | F12 |

The Variables and Call Stack panels follow the paused program. The same
debugger is available in a terminal with `ppl debug FILE`.

When something goes wrong in the IDE itself, **Help → Diagnostics…** shows
the build, the log and crash-report folders, the firmware session's state and
its last error. **Copy debug info** copies a summary for a bug report; see
[Debugging](../development/debugging.md).

While the editor has focus, F5, F7, F9 and the other debugger keys are IDE
commands. Press calculator keys with the mouse or the
[PC keyboard map](keyboard.md#pc-keyboard); use Mod+P or PgUp for Plot.

## Choose the engine

The calculator starts on **G1 Firmware** when the firmware is configured and
its files pass a quick check, and on **Native PPL** otherwise. Choose
*Automatic* (the default), *G1 Firmware* or *Native PPL* under **Run →
Engine**; the choice is remembered. If the firmware can't start, the calculator
shows Native PPL and the status bar and calculator panel say why.
[The calculator](calculator.md#engines) explains the difference.

The keyboard and on-screen keys always go to the local emulator. They never
press keys on a USB calculator.

## Send to your calculator

**Send to calculator** (Ctrl+Shift+U) saves and checks the program, then creates
it on a connected HP Prime and verifies it by reading it back. If the name
exists, the IDE backs up the calculator's copy and asks before replacing it.
[Send programs](../device/send-programs.md) has the details and limits.

## Compare with your calculator

The toolbar's **Compare screens** toggle (also **View → Compare Screens
Panel**) keeps a comparison beside the editor and remembers whether it is
shown.

1. Start the program on the calculator yourself. The IDE never presses
   calculator keys.
2. Click **Refresh both**. The panel captures the selected emulator engine and
   reads the physical screen.
3. The panel labels the engine and capture times and compares the full
   320×240 images in RGB565, with optional magenta highlighting of
   differences. It warns when the emulator frame changed during capture.

Captures are snapshots: refresh after changing either display. Restarting the
emulator clears the images. **Tools → Save Emulator Screenshot…** saves the
emulator screen alone.
