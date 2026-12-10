# Install and build

Build the emulator from source and open it for the first time. You need about
ten minutes and no calculator: the Native PPL engine is built in, and the
original firmware is an optional extra.

## What you need

- **Rust 1.85 or newer** with Cargo ([rustup.rs](https://rustup.rs)).
- **Your platform's C/C++ build tools**, listed below.
- **A graphical desktop session** for the IDE and the calculator window. The
  command line works without one.

| Platform | Install |
|---|---|
| **macOS** (Apple Silicon) | Xcode Command Line Tools (`xcode-select --install`) and CMake (`brew install cmake`). USB uses IOKit, so nothing else is needed. |
| **Debian, Ubuntu** | `sudo apt install build-essential clang libclang-dev cmake libudev-dev pkg-config` |
| **Fedora** | `sudo dnf install gcc gcc-c++ clang clang-devel cmake systemd-devel pkgconf libatomic` |
| **Windows** | Visual Studio Build Tools with the C++ workload. Windows builds the Native engine; the original-firmware backend is not built there. |

CMake builds the bundled Unicorn CPU emulator that the firmware backend uses.
On Linux the backend links `libatomic`, which some distributions package
separately.

## Build and run

```bash
git clone https://github.com/golba98/hp-prime-emulator.git
cd hp-prime-emulator
cargo run --release --bin ppl -- gui
```

The first build takes a few minutes. Later runs reuse it. The IDE opens with
the calculator beside the editor; see [The desktop IDE](ide.md).

To open the calculator on its own instead:

```bash
cargo run --release --bin ppl -- calc
```

### A shorter command

Every example in these docs starts with `ppl`. Define it once per shell
session (or in your shell profile) so it runs the release build from the
repository:

```bash
alias ppl='cargo run --quiet --release --manifest-path /path/to/hp-prime-emulator/Cargo.toml --bin ppl --'
```

On Windows PowerShell, use a function instead:

```powershell
function ppl { cargo run --quiet --release --manifest-path C:\path\to\hp-prime-emulator\Cargo.toml --bin ppl -- @args }
```

### Where the build goes

The repository's `.cargo/config.toml` puts build output in
`../.cache/prime-emulator-target-compact`, beside the repository folder rather
than inside it. Unicorn's bundled build rejects paths that contain spaces, so a
space-free target directory keeps the firmware backend buildable wherever you
clone the repository. The finished programs are `ppl` (and `prime-emulator`,
the firmware helper) under its `release/` folder.

## Optional: the original firmware

The firmware engine runs in a helper program, `prime-emulator`, which must sit
beside `ppl`. Build both together:

```bash
cargo build --release --bin ppl --bin prime-emulator
```

You also need your own copy of HP's G1 firmware files. They are not included.
[Original firmware](firmware.md) explains which files you need and how to point
the emulator at them, and `ppl doctor --engine firmware` lists anything still
missing. The firmware engine is verified on Linux and on macOS (Apple
Silicon).

## Optional: CAS

Symbolic CAS commands in the Native engine use an optional helper built on the
Giac library. Install Giac's development package (`libgiac-dev` on Debian,
`giac-devel` on Fedora), run `bash tools/giac-helper/build.sh`, and set
`PPL_CAS_HELPER` to the resulting executable. Without it, everything else works
and CAS requests report that the helper is unavailable. See
[tools/giac-helper](https://github.com/golba98/hp-prime-emulator/blob/main/tools/giac-helper/README.md)
for details, including the macOS situation and licensing.

## Optional: a physical calculator

The `ppl device` commands and the IDE's **Send to calculator** talk to an HP
Prime over USB.

- **macOS and Windows:** no setup is needed.
- **Linux:** your user needs read and write access to the calculator's USB HID
  device. A udev rule is the usual way, for example
  `/etc/udev/rules.d/70-hp-prime.rules` containing
  `SUBSYSTEM=="hidraw", ATTRS{idVendor}=="03f0", TAG+="uaccess"`. Reload the
  rules (`sudo udevadm control --reload && sudo udevadm trigger`) and plug the
  calculator in again.

Check the connection with `ppl device detect`. Close HP Connectivity Kit
first: only one program can own the calculator's USB connection at a time.

## Check your setup

```bash
ppl doctor --engine native   # the built-in Native engine
ppl doctor                   # the optional firmware files and helper
ppl run examples/HELLO.ppl   # prints a greeting
```

`ppl doctor` never boots firmware or opens USB. It exits with 0 when
everything it checks is ready and 2 when something needs attention.

## Troubleshooting

| Problem | Fix |
|---|---|
| CMake or Unicorn errors mentioning a path with spaces | Keep the target directory from `.cargo/config.toml`, or set `CARGO_TARGET_DIR` to a path without spaces. |
| `cannot find -latomic` on Linux | Install your distribution's `libatomic` package. |
| `libudev` or `pkg-config` not found | Install the Linux packages in the table above. |
| The window does not open | The IDE and `ppl calc` need a desktop session; `ppl run` works without one. |
| `Calculator ready` never appears | Check the USB cable and the Linux udev rule, close Connectivity Kit, then run `ppl device detect`. |
