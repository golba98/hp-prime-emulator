# Architecture

How the emulator is put together: the crates in the Cargo workspace, how a
program flows from source to screen, and the design rules every crate follows.

```
Cargo.toml (workspace, resolver 3, edition 2024)
crates/
  ppl-math        HP Prime numeric model (12-digit BCD reals, HpInt #FFh, complex, formatting)
  ppl-syntax      Source loader (UTF-8, UTF-16LE, container headers), lexer, Pratt parser, AST, diagnostics
  ppl-compiler    Built-in signature tables, semantic analysis, scopes and bytecode generator
  ppl-vm          Stack machine, copy-on-write Value model, runtime built-ins, Host abstraction, debugger hooks
  ppl-graphics    Headless GROB framebuffers (G0–G9, DIMGROB), rasterizer, font rendering, PNG I/O
  ppl-cas         Supervised external Giac process for CAS evaluation (optional helper in tools/giac-helper)
  ppl-engine      GUI-independent Native and managed firmware backends, firmware configuration
  prime-emulator  Firmware helper: runs the original G1 armfir.elf under Unicorn with host-side OS services
  ppl-device      USB HID access to a physical HP Prime (hplp framing, CRC-16, detection, screenshots, transfers)
  ppl-programs    Shared, guarded program management on a physical calculator, with durable recovery
  ppl-compat      Differential testing: TOML suites, device program generation, evidence recording
  ppl-gui         Desktop IDE (eframe/egui: editor, debugger, calculator, problems) and the calculator window
  ppl-cli         The `ppl` executable
  ppl-bench       Criterion benchmarks for the front end, compiler, VM, graphics and GUI scaler
```

---

## Data flow

```
PPL Source (.hpprgm / .ppl / text)
    │
    ▼
[ppl-syntax] ── Lexer & Pratt Parser ──► AST & Diagnostics
    │
    ▼
[ppl-compiler] ── Semantic Analysis & Codegen ──► Bytecode & Span Table
    │
    ▼
[ppl-vm] ── Stack VM & Host Trait ◄──► [ppl-graphics] Framebuffer G0–G9
    │                                          │
    ▼                                          ▼
[ppl-cli / ppl-gui] (Headless CLI / Debugger / Native Window / Hardware Differential Testing)
```

---

## Design principles

1. **Exact Precision Semantics:** Reals use 12 significant decimal digits with an exponent range of ±499. Operations preserve genuine calculator roundoff and formatting rules rather than IEEE binary floating-point artifacts.
2. **Copy-on-Write Memory Model:** Values use `Rc` and `Rc::make_mut` to implement strict pass-by-value semantics. Assigning or passing lists and matrices never creates unexpected reference aliases.
3. **Decoupled Architecture:** `ppl-vm` and `ppl-graphics` have zero window system dependencies. They execute headlessly across all environments and unit tests without requiring a display server or physical GPU.
4. **Hardware Differential Loop:** Calculator compatibility is measured empirically against a real HP Prime G1 using differential test suites (`ppl compare`), verifying that emulator behavior faithfully converges to physical calculator hardware.

---

## Editor and diagnostics

The IDE editor never tokenizes PPL itself. Highlighting, bracket
matching, auto-indent, the outline and completion all come from the real
lexer through `ppl_compiler::highlight`.

Diagnostics fall into four classes: Syntax, Semantic, Compatibility and
Runtime. A command the emulator lacks is a Compatibility warning, never an
error.

- Editor architecture, caching, performance and tests:
  [Editor](editor.md).
- Diagnostic classes, every code, and the evidence behind each language
  rule: [Diagnostics](../reference/diagnostics.md).
