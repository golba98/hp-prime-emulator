# The calculator

Use the emulated HP Prime on its own, in a small borderless window, or inside
the IDE. This page explains the two engines, the calculator window and what
the Native calculator can do today.

<p align="center"><img src="../assets/calculator.png" alt="The calculator window" width="300"></p>

## Open the calculator window

```bash
ppl calc
ppl calc --zoom 150 --on-top
ppl calc --engine native
ppl calc examples/FIREWORKS.hpprgm   # also loads a program into the hidden IDE
```

The window keeps its size, position and level between runs.

- **Move it** by dragging the housing.
- **Menu:** right-click the housing, or use the **···** button over the top
  bezel, for zoom, Always on top, appearance, engine, Home/Programs and
  **Open IDE**.
- **Zoom:** ⌘+ and ⌘− step through the presets, ⌘0 returns to 100% (Ctrl on
  Linux and Windows). A zoom larger than the display is reduced to fit.
- **Quit:** ⌘W (Ctrl+W).

In the IDE, **Detach** in the calculator panel moves the calculator into the
same kind of window, and closing it returns the calculator to the panel. The PC
keyboard works the same in both; see [Keyboard and typing](keyboard.md).
Hold Mod (⌃ on macOS, Alt on Linux and Windows) to see which PC key presses
each calculator key.

## Engines

| | Native PPL | G1 Firmware |
|---|---|---|
| What runs | This project's own Rust implementation of the calculator and PPL | HP's original G1 firmware under ARM emulation |
| Needs | Nothing | Your own firmware files ([Original firmware](firmware.md)) |
| Platforms | Linux, macOS, Windows | Linux, macOS (Apple Silicon) |
| Fidelity | Growing; see [what is not yet available](#not-yet-available) | The real calculator's behaviour |

**Engine → Automatic** (the default) starts G1 Firmware when it is configured
and its files pass a quick check, and Native PPL otherwise. *G1 Firmware* and
*Native PPL* force one; your pick is remembered. `--engine
auto|native|firmware` chooses for a single launch of `ppl calc` or `ppl gui`
without changing the saved choice.

If the firmware can't be used (a missing file, or a session that fails or is
not ready within 30 seconds), the calculator shows Native PPL and says why: in
the IDE's status bar and calculator panel, or on the housing above the screen
in `ppl calc`. Nothing is drawn over the calculator's own screen.

## The Native calculator

The Native engine needs no firmware. It provides:

- **Home** expression evaluation with typed `Ans`, and separate Home and CAS
  histories.
- **Programs:** a catalog filled from the IDE's open editor tabs. The catalog
  runs the current editor revision.
- **Apps:** the Application Library with 17 apps, including Function,
  Statistics 1Var and 2Var, Geometry and Spreadsheet. See
  [Calculator apps](apps.md).
- **Settings, variables and drafts** saved in a Native profile.

### Home Settings

**Shift+Home** opens Home Settings. Tap a field to focus it and its arrow to
open the choices; Up, Down and Enter also navigate and select. The two pages
cover:

- angle measure, six number formats and digit grouping;
- entry mode and integer settings (base, bits, signed);
- complex display and permission;
- Home font size and Textbook Display.

Changing the number format or grouping repaints earlier numeric results. Copy
keeps the canonical input, so grouping marks never become argument separators.

**Integers.** Signed integers allow up to 63 magnitude bits; unsigned integers
allow 64. Edit Integer works on a copy of the selected history result or `Ans`.
Copying an integer from history keeps its width, sign and base.

### Numeric model

New Native profiles use the current numeric model (build 15751); existing
profiles keep the legacy model (15157). The IDE banner shows which one is
active. The current model keeps supported exact integers, rationals and
multiples of π behind the rounded display, Copy restores their calculator
source, and these values survive a restart. Numeric matrix cells use decimal
values, as on the calculator.

### Clock

In the desktop app, the Native calculator's status bar and the `DATE` and `TIME`
commands use your computer's local time, with daylight saving. The firmware
engine keeps its own clock, and headless `ppl run` uses a fixed date so that
runs repeat.

### Fonts

The Native calculator uses HP's calculator fonts when your configured firmware
resources supply them (`factory_a` or `init_data` in
[firmware.toml](firmware.md#configure-the-files)). `PPL_PRIME_FONT_RESOURCE=/path/to/armfir.dat`
selects that archive directly, for the desktop calculator and headless Native
runs. No HP fonts are bundled: without resources, Native uses the bundled
DejaVu font. The IDE's code and text fonts are separate from the calculator
fonts.

### Not yet available

- Language, RPN, clock and theme settings, exam mode and advanced CAS settings.
- Graph 3D, DataStreamer, saving custom apps and app Reset.
- Complete app and navigation coverage; the details are listed per app in
  [Calculator apps](apps.md#not-yet-available).

[Screen parity](../reference/ui-parity.md) lists which Native screens match the
firmware pixel for pixel.

## The G1 Firmware calculator

With the firmware engine, the calculator is HP's own software: every app,
menu, CAS function and setting behaves as on a real G1. The emulator adds
session controls in the calculator panel and under **Run → G1 Firmware
calculator**:

- **Power off** is the calculator's own OFF (sleep). Normal OFF is also when
  the firmware saves its storage.
- **Shut down** turns the calculator off and ends the emulator session.
- **Restart** restarts the session.
- **Save live state** and **Resume live state** save the running session and
  return to it later.
- **Import to calculator** copies the current editor program into the firmware
  calculator's Program Catalog.

Closing the IDE, Restart and Shut down wait for the firmware's OFF to finish
(usually under two seconds, at most 40). Changes since the last OFF can be lost
if the emulator is killed. [Original firmware](firmware.md#storage-and-recovery)
explains storage checkpoints and recovery.
