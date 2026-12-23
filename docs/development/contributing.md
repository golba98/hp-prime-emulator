# Contributing

Everything you need to change the emulator: where things live, how to build and
test, the safety rules for real calculators, and how documentation is
published. Start with [Install and build](../guide/install.md) to get a working
build.

## Repository tour

| Folder | What is in it |
|---|---|
| `crates/` | The Rust workspace: 14 crates, described in [Architecture](architecture.md) |
| `docs/` | This documentation, which is also the source of the website |
| `examples/` | Small PPL programs (`HELLO.ppl`, `SQUARE.ppl`, `FIREWORKS.hpprgm`) |
| `tests/` | Compatibility suites (`compat/`), diagnostics corpus, differential and parity cases, GUI smoke tests, fixtures |
| `scripts/` | Build wrapper, firmware extraction, research and acceptance tools ([Scripts](scripts.md)) |
| `tools/giac-helper/` | The optional Giac CAS helper, built separately |
| `research/`, `evidence/` | Full-system emulation research and machine-readable milestone evidence (read by some tests) |

A few crates to know first:

- `ppl-syntax`, `ppl-compiler`, `ppl-vm`: the Native PPL pipeline. A new
  built-in starts in `ppl-compiler/src/builtins.rs` (its signature and status)
  and is implemented in `ppl-vm`.
- `ppl-gui`: the IDE and the calculator, including the Native apps.
- `prime-emulator`: the firmware helper. `ppl-engine` drives it.
- `ppl-device` and `ppl-programs`: everything that touches a physical calculator.

## Build, test and lint

```bash
cargo build --workspace
cargo test --workspace
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
```

CI runs the same checks on Linux, macOS (Apple Silicon) and Windows; Windows
skips the `prime-emulator` crate. A fourth job checks that the workspace still
compiles on the oldest supported Rust, the `rust-version` in `Cargo.toml`.
Every PR must pass all four.

`scripts/emulator/run.sh` is an equivalent wrapper around Cargo that also works
from a temporary worktree (see [Scripts](scripts.md#build-check-and-run)).

### Tests that need firmware

Ordinary tests never need HP's firmware. Tests of the firmware engine read their
files from `PRIME_TEST_FIRMWARE`, `PRIME_TEST_FACTORY_A`, `PRIME_TEST_OS_ROM`,
`PRIME_TEST_INIT_DATA`, `PRIME_TEST_RUNNER` and related variables, and skip
themselves when these are unset, printing `SKIP` with the reason.
`PPL_TEST_SKIP_LOG=FILE` collects those lines. A skipped test is not evidence
that the firmware ran. Run them in release mode with one test thread:

```bash
cargo test --release -p prime-emulator -- --test-threads=1
```

### GUI tests

GUI end-to-end tests drive the real IDE through scripted automation
(`PPL_IDE_AUTOMATION`). On Linux they run on a private Xvfb display; see
[tests/ide_xvfb_smoke](https://github.com/golba98/hp-prime-emulator/blob/main/tests/ide_xvfb_smoke/README.md).
On macOS, run GUI automation with a scratch `HOME` and
`PPL_APP_STATE_DIR=DIR`, so it does not touch your own IDE preferences.

### When a test fails

Failing pixel tests save `expected.png`, `actual.png` and `diff.png` under
`PPL_TEST_ARTIFACTS_DIR`, and `PPL_TEST_TIME_SCALE=N` loosens timing bounds on
a slow machine. CI lists skipped tests in its summary and uploads this
evidence when a job fails. [Debugging](debugging.md) covers logs, traces and
crash reports.

### Script tests

```bash
for d in scripts/tests scripts/emulator scripts/compat; do
  python3 -m unittest discover -s "$d" -p 'test_*.py'
done
```

CI runs all of them on Linux. The research tests skip without the optional
`capstone` and `pillow` packages.

### Compatibility

[Compatibility testing](compatibility-testing.md) explains the tools that
compare the emulator with the firmware and with a real calculator.

## Real calculators are real

A connected HP Prime holds someone's programs. The project's rules:

- Never overwrite or delete existing user programs. `ppl device send` only
  creates new programs and refuses an existing name.
- Disposable test objects use `ZZT_*` names. Ordinary programs are never
  cleaned up automatically.
- Deleting or replacing an ordinary program happens only on the user's explicit,
  per-program confirmation. Tests and agents never send, replace or delete on a
  physical calculator without separate permission; the IDE's device link
  refuses to open a calculator under `cfg(test)`.
- No firmware writes, date or time changes, or undocumented memory writes.
  Remote key injection (`EC`) is opt-in (`--auto-run`) and off by default.
- Hardware results are never fabricated: only genuine calculator evidence may
  be marked `VERIFIED`.

[Hardware testing](hardware-testing.md) describes the repeatable experiments.

## Documentation

The Markdown under `docs/` is the source of the documentation website, built
with [mdBook](https://rust-lang.github.io/mdBook/). It also reads well on
GitHub.

```bash
cargo install mdbook --version 0.5.4 --locked
mdbook serve --open        # live preview at http://localhost:3000
```

When you add or rename a page:

1. Put it in the section that matches its reader: `guide/` (using the
   emulator), `device/` (a physical calculator), `reference/`, `development/`,
   `research/` or `history/` (dated reports).
2. Add it to `docs/SUMMARY.md`, which is the website's sidebar, and to
   `docs/README.md` if readers should find it from the start page.
3. List it in `scripts/maintenance/public-documentation.json`. Every public
   Markdown file must be listed there.
4. Run the check, which also finds broken relative links:

   ```bash
   python3 scripts/maintenance/check_documentation.py
   ```

Write each page for one reader. Start with a short paragraph saying what the
page helps them do, use a lowercase-hyphenated file name, and keep dated
progress reports in `history/` rather than in guides. Links that leave `docs/`
should be full GitHub URLs, so they also work on the website.

Pushing to `main` rebuilds and publishes the website through
`.github/workflows/docs.yml`.

## Pull requests

- Branch from the latest `main` and keep one topic per PR.
- CI must pass on all platforms, including the documentation check and the
  website build.
- PRs are squash-merged.

AI coding agents also follow [AGENTS.md](https://github.com/golba98/hp-prime-emulator/blob/main/AGENTS.md)
and [checkout ownership](worktree-ownership.md).
