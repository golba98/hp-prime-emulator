<div align="center">

<img src="docs/assets/calculator.png" alt="The emulated HP Prime calculator" width="210">

# HP Prime Emulator

**Write, run and debug HP Prime PPL programs on your desktop.**

[![Rust CI](https://github.com/golba98/hp-prime-emulator/actions/workflows/rust.yml/badge.svg)](https://github.com/golba98/hp-prime-emulator/actions/workflows/rust.yml)
[![Docs](https://img.shields.io/badge/docs-website-1d5fbf)](https://golba98.github.io/hp-prime-emulator/)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[**Documentation**](https://golba98.github.io/hp-prime-emulator/) ·
[Install](docs/guide/install.md) ·
[IDE](docs/guide/ide.md) ·
[Calculator](docs/guide/calculator.md) ·
[Command line](docs/guide/cli.md)

</div>

<br>

![The IDE: a PPL program in the editor and the calculator running it](docs/assets/ide.png)

## Features

- **A PPL IDE.** Syntax highlighting, live diagnostics, a step debugger and the
  calculator beside your code.
- **The calculator, on its own.** A borderless desktop calculator with Home,
  CAS, programs and the main apps, driven by your keyboard or mouse.
- **No firmware needed.** The Native engine, written in Rust, runs PPL with the
  calculator's 12-digit decimal arithmetic and graphics.
- **Or HP's original firmware.** Bring your own G1 firmware and run the real
  calculator software under ARM emulation, on Linux and macOS.
- **Works with your calculator.** Send programs over USB, mirror its screen and
  compare it with the emulator, pixel for pixel.
- **Scriptable.** Check, run and test programs headlessly, with JSON output.

## Quick start

You need [Rust](https://rustup.rs) and your platform's build tools
([details](docs/guide/install.md)).

```bash
git clone https://github.com/golba98/hp-prime-emulator.git
cd hp-prime-emulator
cargo run --release --bin ppl -- gui
```

Or open just the calculator, or run a program in the terminal:

```bash
cargo run --release --bin ppl -- calc
cargo run --release --bin ppl -- run examples/HELLO.ppl
```

## Documentation

| | |
|---|---|
| **Get started** | [Install and build](docs/guide/install.md) · [The desktop IDE](docs/guide/ide.md) · [The calculator](docs/guide/calculator.md) · [Calculator apps](docs/guide/apps.md) |
| **Go further** | [Command line](docs/guide/cli.md) · [Keyboard](docs/guide/keyboard.md) · [Original firmware](docs/guide/firmware.md) |
| **Real calculator** | [Send programs](docs/device/send-programs.md) · [Live screen](docs/device/live-screen.md) · [Automation](docs/device/automation.md) |
| **Reference** | [Built-in commands](docs/reference/commands.md) · [Diagnostics](docs/reference/diagnostics.md) · [Screen parity](docs/reference/ui-parity.md) |
| **Contribute** | [Contributing](docs/development/contributing.md) · [Architecture](docs/development/architecture.md) · [Research](docs/research/firmware.md) |

Everything is also on the [documentation website](https://golba98.github.io/hp-prime-emulator/).

## Status

The Native engine knows 179 PPL built-in commands, and its calculator screens
are compared with HP's firmware key by key. Compatibility and app coverage are
still growing: check [built-in command support](docs/reference/commands.md) and
test the programs that matter to you. The firmware engine runs HP's own software, so it behaves
like a real G1.

## License

[MIT](LICENSE). HP's firmware is proprietary and is not included. Fonts and
third-party dependencies keep their own licenses; see
[firmware research](docs/research/firmware.md#research-background) for sources
and licensing.

This is an independent project, not affiliated with or endorsed by HP.
