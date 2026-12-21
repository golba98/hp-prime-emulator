# Original firmware

Run HP's own G1 calculator software inside the emulator. You get the real
calculator's apps, CAS, menus and PPL compiler, exactly as on the hardware.
This page explains what you need, how to point the emulator at it, and how to
check that it works.

The firmware engine is optional. Everything else works without it, using the
Native PPL engine.

> **Bring your own firmware.** HP's firmware is proprietary. It is not included
> in this repository, and the emulator never downloads or redistributes it.
> Keep the files outside the repository.

## What you need

- **The emulator and its helper.** The firmware runs in a helper program,
  `prime-emulator`, which must sit beside `ppl`:

  ```bash
  cargo build --release --bin ppl --bin prime-emulator
  ```

  The engine runs on **Linux** and **macOS (Apple Silicon)**. It is not built on
  Windows.
- **HP Prime G1 firmware 2.4.2** (dated 2026-09-09), HP's update package for the
  G1, available from [hpcalc.org](https://www.hpcalc.org/details/7469). The
  helper checks the firmware's SHA-256: compiling and running programs needs
  this exact build.
- **mtools** (`mcopy`) to unpack the factory files: `brew install mtools` on
  macOS, or your distribution's `mtools` package.

From the update package you need these files:

| Setting | File | Required |
|---|---|---|
| `firmware` | `armfir.elf`, the calculator software (an ARM ELF file) | Yes |
| `factory_a` | The unpacked factory drive A (contains `programs/misc/armfir.dat`) | Yes |
| `os_rom` | `PRIME_OS.ROM` | No |
| `init_data` | Initialized storage (`A` and `C` folders) from a first boot | No |
| `runner` | The `prime-emulator` helper, if it is not beside `ppl` | No |

## Unpack the factory files

The factory drive A is a FAT16 image inside `PRIME_APP.DAT`. Extract it with
the bundled script, into a folder outside the repository:

```bash
scripts/emulator/prepare_factory_a.sh /path/to/PRIME_APP.DAT ~/.local/share/hp-prime-emulator/firmware/2.4.2
```

This creates `.../2.4.2/A/`, which includes `programs/misc/armfir.elf` and
`programs/misc/armfir.dat`. Without `init_data`, each run starts from fresh
factory storage, with the calculator's first-run setup.

## Configure the files

Put the paths in `~/.config/hp-prime-emulator/firmware.toml`:

```toml
# HP Prime G1 firmware 2.4.2 (2026-09-09)
firmware  = "/home/me/.local/share/hp-prime-emulator/firmware/2.4.2/A/programs/misc/armfir.elf"
factory_a = "/home/me/.local/share/hp-prime-emulator/firmware/2.4.2/A"
os_rom    = "/home/me/.local/share/hp-prime-emulator/firmware/2.4.2/PRIME_OS.ROM"   # optional
# init_data = "..."   # optional: initialized A/ and C/ storage
# runner    = "..."   # optional: the prime-emulator helper
```

- The keys are `firmware`, `factory_a`, `os_rom`, `init_data` and `runner`.
  Unknown keys are an error.
- Relative paths are relative to the file's own folder.
- The file lives in `$XDG_CONFIG_HOME/hp-prime-emulator/` when that variable is
  set, otherwise `~/.config/hp-prime-emulator/`, on macOS too. `PPL_CONFIG`
  points at a different file.

Each setting can also come from a command-line flag or an environment
variable. For every setting separately, a flag wins over the environment
variable, which wins over `firmware.toml`:

| Setting | Flag | Environment variable |
|---|---|---|
| `firmware` | `--firmware` | `PPL_FIRMWARE` |
| `factory_a` | `--factory-a` | `PPL_FACTORY_A` |
| `os_rom` | `--os-rom` | `PPL_OS_ROM` |
| `init_data` | `--init-data` | `PPL_FIRMWARE_INIT_DATA` |
| `runner` | `--firmware-runner` | `PPL_FIRMWARE_RUNNER` |

The helper is looked up from the explicit setting, then beside the running
`ppl`, then on `PATH`. An explicit path that is wrong is an error; it never
falls through to another helper.

### In the IDE

Choose **G1 Firmware** in the calculator's Engine menu, then **Configure
firmware…** in the calculator controls. Browse to the firmware ELF, factory A
folder, optional OS ROM and initialized storage, the helper and a calculator
profile. **Validate firmware resources** checks the files; the paths apply at
the next session start.

## Check that it works

```bash
ppl doctor                 # or: ppl doctor --engine firmware --json
ppl run examples/HELLO.ppl --engine firmware
ppl calc --engine firmware
```

`ppl doctor` reports every missing file, platform support and whether the
helper can be run. It uses the same flags, variables and `firmware.toml` as a
real run, but never boots the firmware or opens USB. It exits with 0 when ready
and 2 when something needs attention. A valid ELF header is only a header
check; the session itself confirms compatibility at startup.

The helper must match `ppl`. Doctor asks it for its session protocol and the
commit it was built from, and warns when the helper binary is older than its
sources. `cargo run --bin ppl` does not rebuild the helper, so after changing
it run `cargo build --release -p prime-emulator`. When the helper stops during a
session, the error names its exit code or signal and ends with its last stderr
lines. [Debugging](../development/debugging.md#the-firmware-engine) has the
logs and trace switches.

## Which engine runs

- **`ppl run` and `ppl check`:** an explicit `--engine` wins, then
  `PPL_ENGINE`. Without either, the firmware runs when its files are
  configured and no Native-only option is used; otherwise Native.
- **`ppl calc` and the IDE calculator:** **Automatic** (the default) starts the
  firmware when it is configured and passes the check, and falls back to
  Native PPL with a notice outside the calculator screen.
- **IDE Run, Check and Debug** use Native PPL unless you choose **Run → Run,
  Check and Debug on → G1 Firmware**.

## Storage and recovery

Normal OFF is when the calculator saves. After the firmware finishes OFF, the
session publishes a versioned, checksummed storage checkpoint.

- **Power off** is the calculator's OFF (sleep); **Shut down** also ends the
  session. Closing the IDE, Restart and Shut down wait for OFF (usually under
  two seconds, at most 40).
- After an unclean exit, startup restores the last intact compatible
  checkpoint and archives the interrupted storage under the profile's
  `.recovery` folder. A startup baseline recovers the initial storage when no
  OFF checkpoint exists.
- Corrupt or incompatible checkpoints never overwrite current storage; startup
  stops if no safe one remains. Keep these files when diagnosing recovery.
- Checkpoints hold storage only, not the live CPU and RAM state or unsaved
  edits: changes since the last OFF can be lost. They are kept without
  automatic pruning, so allow disk space for full copies.
- Cold reset is done by the host: it moves storage aside and seeds factory
  storage, like a factory reset. Checkpoints are recovery copies, not a
  substitute for exporting important programs.

## Limits

- The emulated heap is 256 MiB, while a G1 has 32 MB of RAM, so low-memory
  behaviour can differ. `prime-emulator run --heap-budget-mib 32 ...` limits
  guest heap allocations to study memory pressure. It is not an equivalence
  with the physical calculator; record the budget with any result.
- Auto power-off is not emulated.
- With the firmware engine, `ppl run` accepts real-number arguments only and
  rejects `--no-time-limit`. Default limits: 60 s boot, 30 s check, 30 s run,
  360 s overall (`--timeout-s`).
- To compare with a calculator running another build, such as 15157, see the
  [M15 parity report](../history/M15_PARITY_REPORT.md).

## macOS notes

Build the CLI and the helper together, as above. You also need the Xcode
Command Line Tools, CMake (Unicorn is built from source) and mtools for
`prepare_factory_a.sh`.

On Apple Silicon the emulator counts guest instructions per translated block
instead of per instruction, because Unicorn's per-instruction hook is very
slow there (the first-run screen would never become idle). A long slice can run
up to one block past its budget; the count stays exact.
`PRIME_EMULATOR_SLICE_ACCOUNTING=block` or `=instruction` overrides the choice
on any platform. A busy PPL loop runs at about 30 million guest instructions
per second on an M1 Pro. [Firmware research](../research/firmware.md#macos-apple-silicon)
has the measurements and the verification record.
