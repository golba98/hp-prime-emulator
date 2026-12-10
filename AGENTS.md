# AGENTS.md

This file provides guidance to AI coding agents when working with code in this repository.

## What This Project Does

A high-fidelity native Rust emulator and differential testing harness for HP Prime PPL (`.hpprgm`) calculator programs.
The pipeline parses PPL source with a typed Pratt parser, compiles to native bytecode with line/column span tracking, and executes on an isolated stack VM with accurate 12-digit BCD decimal arithmetic, Copy-on-Write value semantics, headless GROB graphics, and hardware differential verification against a physical HP Prime G1.

## Workspace Crates

| Crate | Responsibility |
|---|---|
| `ppl-math` | 12-digit decimal `Real` (±499 exponent), `HpInt` (`#FFh`), `Complex`, formatting |
| `ppl-syntax` | Source loader (UTF-8, UTF-16, container headers), lexer, Pratt parser, typed AST, diagnostics |
| `ppl-compiler` | Builtin specifications, semantic analysis, scoping, bytecode compiler |
| `ppl-vm` | Stack VM, Copy-on-Write `Value`, collections (1-based), builtins, `Host` trait, debugger hooks |
| `ppl-graphics` | Headless GROB G0–G9 pixel buffers, Bresenham drawing, DejaVu Sans font, PNG read/write, RGB565 diff |
| `ppl-cas` | Supervised external Giac process for CAS evaluation (optional helper in `tools/giac-helper`) |
| `ppl-engine` | GUI-independent Native and managed firmware backends, firmware configuration |
| `prime-emulator` | Firmware helper: runs the original G1 `armfir.elf` under Unicorn with host-side OS services |
| `ppl-device` | USB HID communication (`03f0:1541`/`0441`/`2441`), `hplp` framing, CRC16, screenshots, guarded file transfer |
| `ppl-programs` | Shared, guarded program management on a physical calculator, with durable recovery |
| `ppl-compat` | Differential test suites (TOML), emulator runner, device program synthesis, note parser, evidence reports |
| `ppl-gui` | Desktop IDE (eframe/egui: editor, debugger, calculator, problems) and the calculator window |
| `ppl-cli` | `ppl` binary CLI |
| `ppl-bench` | Criterion benchmarks for the front end, compiler, VM, graphics and GUI scaler |

## Commands

```bash
# Build the workspace
cargo build --workspace

# Run all workspace unit & integration tests
cargo test --workspace

# Run formatting and linting
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings

# Execute a PPL program headlessly (PRINT to stdout, optional PNG)
cargo run --bin ppl -- run examples/FIREWORKS.hpprgm --png out.png

# Launch the native interactive GUI window
cargo run --bin ppl -- gui examples/FIREWORKS.hpprgm

# Open the calculator alone in its borderless window
cargo run --bin ppl -- calc --zoom 100

# Run the interactive step debugger
cargo run --bin ppl -- debug examples/FIREWORKS.hpprgm

# Differential testing against test suites
cargo run --bin ppl -- compare tests/compat/cases/core.toml

# Print device program without calculator interaction
cargo run --bin ppl -- compare tests/compat/cases/core.toml --print-program

# Compare the Native calculator's screens with the G1 firmware, key by key
# (needs the firmware configured; see docs/reference/ui-parity.md)
cargo run --release --bin ppl -- parity run

# Talk to a connected physical HP Prime over USB (read-only)
cargo run --bin ppl -- device detect
cargo run --bin ppl -- device info
cargo run --bin ppl -- device screenshot screen.png
```

## Non-Negotiable Rules

1. **Git Restrictions:**
   - Use the assigned repository checkout. Work only in your explicitly assigned checkout and branch; never switch branches in another agent's checkout.
   - Never commit, push, merge, reset, or create pull requests without explicit user authorization.
2. **Physical Hardware Safety:**
   - Connected HP Prime G1 is a real physical device.
   - Never overwrite or delete existing user programs. `ppl device send` only creates new programs; ordinary names are allowed, but an existing name is always refused. Disposable test, cleanup and remote-execution objects must use `ZZT_*` names. Ordinary programs are never auto-cleaned or deleted.
   - **Narrow exception (user-approved):** the user may delete one specifically named ordinary program by running `ppl device delete program NAME --yes` (or by typing the exact name when `--yes` is omitted). Each invocation covers one program on one selected device, with identity check, double read, raw backup, a single `EB`, and independent absence verification. This never permits batch/automatic deletion, deleting other object types or system resources, skipping backups, or deleting during development, tests or agent-initiated work: agents and tests must not run `ppl device delete` against the physical calculator without separate explicit user authorization (read-only `device probe-anchor` / `device get` are fine when the user has allowed device access).
   - **Narrow exception (user-approved): IDE Send → Replace.** In the desktop IDE, *Send to calculator* creates a new program, or, when the name already exists, prepares a backed-up replacement (`ppl_programs::replacement`) that runs only after the user clicks *Replace* in a dialog bound to the exact source hash; editing the source cancels it. Each replacement covers one program, keeps the raw backup in the shared journal (`artifacts/delete`), and is never retried or automatic. Agents and tests must never trigger a send or replacement against the physical calculator without separate explicit user authorization; the IDE's device link refuses to open a calculator under `cfg(test)`.
   - Never perform firmware writes, date/time alterations, or undocumented memory writes.
   - Remote key injection (`EC`) is opt-in only (`--auto-run`) and disabled by default.
   - Hardware results must never be fabricated; only genuine calculator evidence may be tagged as `VERIFIED`.

## Multi-agent ownership and handoff

- Temporary worktrees require a concrete isolation need and registration of owner, branch and task. Completed work returns to the canonical project through Git after explicit handoff.
- Before writes, consult `docs/development/worktree-ownership.md` and shared Git metadata `agent-claims/`. Claim a checkout by atomic directory creation; record owner, task, branch and checkpoint in `claim.json`. Never overwrite or steal an existing claim based on inactivity or missing processes.
- Never modify another active agent's checkout; require an explicit handoff before integration.
- Cleanup requires a clean status, preserved branch history, explicit owner release, and verified preservation of unique ignored/untracked evidence. Recheck ownership and open files immediately before removal; uncertainty blocks removal.
- No push or merge into `main` without explicit user authorization. Ownership records are cooperative coordination, not enforcement against concurrent writes.

## Documentation and publication policy

Before creating documentation, identify its intended reader and lasting purpose.
Internal plans, handoffs, scratch investigations, session summaries, completion
reports and supporting evidence belong in ignored root `.private/`. Read relevant
private context when available; a fresh public clone must work without it.
Keep `.private/CONTEXT.md` short and current, never an append-only transcript.
Public documentation lives in `docs/` and is also published as an mdBook
website (`book.toml`; preview with `mdbook serve`). Every public page is listed
in `docs/SUMMARY.md`; milestone reports go in `docs/history/` and are not
maintained. Update existing public guides when behavior or supported workflows change. Add a
new public page only for a distinct lasting documentation need. Task completion
does not require a Markdown report. Preserve useful context without repetitive
reports or transcripts. Keep curated research, provenance, failures and known
limitations public where they help users and contributors.

Never publish internal notes in commits, PR descriptions, issues, release notes,
logs or uploaded artifacts. Never force-add ignored notes or bypass publication
checks. Review new public Markdown explicitly in
`scripts/maintenance/public-documentation.json`, and run
`python3 scripts/maintenance/check_documentation.py` before publication. Inspect
the outgoing changes and package contents yourself: local hooks can be bypassed,
and CI runs after push, so neither can undo disclosure. Ignoring notes is a local
convention, not access control or backup; fresh clones contain no private notes.
