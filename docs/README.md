# HP Prime Emulator documentation

Write, run and debug HP Prime PPL programs on your desktop, and work with a real
calculator over USB. New here? Start with **[Install and build](guide/install.md)**,
then open **[the desktop IDE](guide/ide.md)**.

## Use the emulator

| Page | What you'll find |
|---|---|
| [Install and build](guide/install.md) | Requirements for macOS, Linux and Windows, the first run, and troubleshooting |
| [The desktop IDE](guide/ide.md) | Editor, layout, running, debugging, and comparing with a real calculator |
| [The calculator](guide/calculator.md) | The calculator window, the two engines, settings and what Native supports |
| [Calculator apps](guide/apps.md) | Function, Statistics, Geometry, Spreadsheet and the Application Library |
| [Keyboard and typing](guide/keyboard.md) | The PC key map, typing and pasting |
| [Command line](guide/cli.md) | `ppl run`, `check`, `debug` and `doctor`, JSON output and exit codes |
| [Original firmware](guide/firmware.md) | Run HP's own G1 firmware: the files you need and how to configure them |

## Your calculator over USB

| Page | What you'll find |
|---|---|
| [Send programs](device/send-programs.md) | From the IDE or `ppl device send`, with the current limits |
| [Browse and export programs](device/programs.md) | List, read and export the programs on a calculator |
| [Live screen](device/live-screen.md) | Mirror the calculator's screen or save screenshots |
| [Delete programs](device/deletion.md) | Delete with a backup and independent verification |
| [Automation and agents](device/automation.md) | JSON commands for scripts and AI agents, and their limits |

## Reference

| Page | What you'll find |
|---|---|
| [Built-in commands](reference/commands.md) | Every PPL command the Native engine knows, and its status |
| [Diagnostics](reference/diagnostics.md) | Diagnostic classes and codes |
| [Screen parity](reference/ui-parity.md) | Which Native screens match the firmware pixel for pixel |
| [USB protocol](reference/usb-protocol.md) | The calculator's HID protocol, as reverse-engineered |

## Contribute

| Page | What you'll find |
|---|---|
| [Contributing](development/contributing.md) | Repository tour, build and test, safety rules, docs workflow |
| [Debugging](development/debugging.md) | Logs, crash reports, tracing a run, minimal reproductions, firmware helper and test evidence |
| [Architecture](development/architecture.md) | The 14 crates and how a program flows through them |
| [Compatibility testing](development/compatibility-testing.md) | The tools that compare the emulator with HP's firmware and hardware |

## Background

- [Research](research/firmware.md): the upstream projects studied, the
  firmware's structure, and how HP's own software works.
- [History](history/README.md): dated milestone reports, kept as a record.

This is an independent project, not affiliated with HP. HP's firmware is not
included.
