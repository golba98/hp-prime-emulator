# Automation and agents

This page is for scripts and AI agents that drive a physical HP Prime through
`ppl device ... --json`. It lists what can be automated today, the single-owner
USB service, the JSON contract and exit codes, and the limits that keep the
calculator safe.

> **What is not possible yet.** No unattended execution backend is verified on
> the reference G1 (`03f0:1541`, build 15157, boot `V0.050.640`). Remote
> navigation, physical Check, Run, dialog dismissal and automatic recovery are
> not verified. Those commands exist but refuse with `unsupported_capability`,
> exit 6, before uploading anything or pressing any key. No emulator result is
> ever substituted for physical execution.

## What works

| Task | Command |
|---|---|
| Identify the calculator and its capabilities | `ppl device status --json` |
| List programs (verified partial inventory) | `ppl device programs list --json` |
| Read or export one program exactly | `ppl device programs show NAME --json`, `programs export NAME --out FILE --json` |
| Capture and inspect the screen | `ppl device ui inspect --json` |
| Check source with the original firmware, locally | `ppl device diagnose FILE --json` |
| Repeated check-and-edit attempts | `ppl device debug FILE --json` |
| Create a new program | `ppl device send NAME FILE` (see [Send programs](send-programs.md)) |
| Delete a program or note | `ppl device delete program NAME --json` (see [Delete programs](deletion.md)) |

Use `ppl device ... --json`, not `ppl run`: `ppl run` executes on the emulator.
Capabilities come from `device status`. Its execution flags stay false. The
separate `object_management.direct_delete` flag is true for the verified
deletion profile, with `mechanism: "usb_delete"`.

These interfaces are present but gated (they refuse with exit 6):

```sh
ppl device ui home --json
ppl device ui programs --json
ppl device ui up|down|esc|enter --json
ppl device ui select FIREWORKS --json
ppl device ui edit FIREWORKS --json
ppl device ui check FIREWORKS --dismiss --json
ppl device run-file examples/FIREWORKS.hpprgm --json
```

The gates are compiled from the actual verification scope, not a user-editable
flag. Legacy key and session research commands remain separate and
unverified; their ability to transmit `EC` does not enable these commands. A
successful USB write is not a verified UI action.

## Recommended agent workflow

1. Read `device status --json`. If more than one calculator is connected,
   select one with `--device ID` (its cryptographic serial ID).
2. Write source with one fresh `ZZT_` export, local helpers and short `LOCAL`
   declarations. Use the emulator's checks while developing, knowing their
   built-in coverage and syntax limits.
3. Check it with `device diagnose` (local original firmware) and read the
   diagnostics.
4. Record request ID, upload state and execution state separately.
5. Accept an execution only when `execution_confirmed` is true and the
   request-correlated result is successful. Keep the evidence paths.
6. On a timeout or disconnect, ask `device status --request-id ID --json` for
   that request's eventual result. Never resubmit the code.
7. After a calculator error, correct the source, use a fresh `ZZT_` name, and
   retry only when no request remains unresolved.

## Local firmware diagnosis

`diagnose` defaults to **local original-firmware compilation**, without USB. It
uses the same backend as `ppl check --engine firmware`, keeping compiler
evidence, diagnostics, firmware and source identities, locations,
cancellation and retained artifacts. There is no native-parser fallback.

```sh
ppl device diagnose examples/FIREWORKS.hpprgm --json
ppl device diagnose examples/FIREWORKS.hpprgm --engine firmware --json
ppl device diagnose examples/FIREWORKS.hpprgm --engine physical --json
```

It needs the firmware files described in [Original firmware](../guide/firmware.md),
from `firmware.toml`, `PPL_*` variables or the flags `--firmware`, `--os-rom`,
`--factory-a`, `--init-data` and `--firmware-runner`. `--timeout-secs` defaults
to 360 and `--artifacts-dir` keeps backend evidence. Missing files or helpers
are explicit failures, never syntax errors. The outer engine is
`firmware_emulator`; physical `check_executed` and `execution_confirmed` stay
false.

The local firmware (G1 2.4.2) is not the physical calculator's build 15157, so
passing it does not prove physical acceptance. `--engine physical` and
`run-file` decode the source and return the unsupported result with source
identity and staging issues, without opening USB.

### Attempts, then agent edits

```sh
ppl device debug ./ZZT_TRIAL.hpprgm --max-attempts 5 --json
# Read the report and session_id; the agent edits the local file.
ppl device debug ./ZZT_TRIAL.hpprgm --resume debug-ZZT_RETURNED_ID --json
```

Each invocation snapshots the source, syncs a journal and writes an
attempt-specific report. The agent does the reasoning and editing: the CLI does
not watch files, change source, rename exports or retry in the background.

- The default budget is five attempts (1–100 allowed). A resumed session keeps
  its budget and device selector.
- Unchanged source after a terminal attempt is refused. One session is locked
  against concurrent use.
- A syntax error reports `syntax_error`, exit 1, and
  `agent_action: edit_local_source_then_resume`.
- A valid local check stops at the physical capability gate
  (`unsupported_capability`, exit 6) with the successful report under
  `firmware_check`. Nothing is uploaded.
- Infrastructure failures consume an attempt so their evidence is kept.

## One exclusive USB owner

Only one program may own the calculator's USB connection. On Unix, run an
explicit foreground service in another terminal (or as a host-managed
subprocess) and send supported requests through its socket:

```sh
SOCK="$XDG_RUNTIME_DIR/ppl-control/device.sock"
ppl device control serve --socket "$SOCK"
ppl device --control-socket "$SOCK" control status --json
ppl device --control-socket "$SOCK" programs show FIREWORKS --json
ppl device --control-socket "$SOCK" ui inspect --json
ppl device --control-socket "$SOCK" mirror
ppl device --control-socket "$SOCK" control stop --json
```

- The socket's directory is created 0700 if absent; an existing one must be
  private, owned by you and not a symlink. The socket is 0600 and is never
  unlinked automatically. There is no background autostart or TCP endpoint.
- Requests are serialized. Ownership passes between operations only at a
  complete response boundary. The mirror behaves as it does standalone.
- The service is read-only: status, screenshots, exact program reads, backup
  inventory and stop. It has no raw-packet, key, upload, deletion or execution
  request. Stop it before running standalone upload or deletion commands.
- A direct command fails as busy while the service holds USB.
- After an inventory, the service retires its connection (backup termination
  is not verified on this firmware); restart it before further operations.
- There is no automatic reconnect or replay after ambiguous I/O. Stop closes
  the host service only; it does not interrupt a calculator program.
- HP Connectivity Kit and other tools ignore this project's lock: keep them
  closed.

## Screen evidence and OCR

`ui inspect` takes two fresh full-resolution captures and keeps the raw PNG,
the decoded RGB PNG and an inspection JSON in a private artifact directory.

Optional local Tesseract (English data) can read text. Install it separately
or pass `--ocr /path/to/tesseract`; it runs without a shell or network with a
five-second limit per image. Recognition is deliberately narrow: the English
Program Catalog title and the syntax-error dialog. Action-critical words need a
confidence of at least 90/100, and both captures must agree. Anything else
stays unknown.

A syntax observation reports `source: physical_screen_ocr`, a nullable column
and unverified program attribution. Inspecting an existing dialog leaves
`check_executed: false`; OCR never enables a navigation capability.

## JSON contract

Each command writes one JSON object (schema version 1) on stdout, including
failures; progress goes to stderr. Clap syntax errors keep conventional stderr
output and exit 2.

| Field | Meaning |
|---|---|
| `device` | Model, PID, firmware, boot version and hashed serial ID |
| `operation` | Requested host operation |
| `uploaded` / `upload_state` | Program installation verification, separate from execution |
| `request_upload_verified` | Request note read-back, when applicable |
| `request_id` | Durable request identity for recovery |
| `execution_state` | `not_requested`, `unknown`, `completed`, `runtime_error`, `mailbox_verified` or experimental `fixed_mailbox_echo_verified` |
| `execution_confirmed` | True only for a successful correlated evaluation; echo probes never qualify |
| `result` / `result_type` | Calculator text and native type code, or null |
| `error` | Structured `kind`, `message` and `exit_code`, or null |
| `evidence_paths` | Local artifacts supporting the response |

An installation can return exit 0 and `uploaded: true` with
`execution_confirmed: false`. `execution_state: unknown` is never permission to
retry, and a trapped runtime error keeps `execution_confirmed` false. Physical
and emulated engines are reported as `physical_g1` and `firmware_emulator`.

Deletion output has `operation_id`, `mechanism`, `backup_created`, per-target
`results`, `deletion_confirmed`, `execution_confirmed`, `cleanup_state` and
`error`. Direct deletion keeps execution false.

### Exit codes

| Exit | Meaning |
|---:|---|
| 0 | The requested operation succeeded; inspect the execution fields |
| 1 | Genuine syntax rejection (local or firmware compiler) |
| 2 | Invalid request, input or refusal |
| 3 | Terminal calculator evaluation error |
| 4 | Emulator resource or interrupt limit |
| 5 | Device discovery, USB, filesystem or inconclusive preflight failure; for deletion also refusal or unresolved outcome |
| 6 | Unverified or unsupported capability or identity |
| 7 | Timeout; execution may remain unknown |
| 8 | Device busy or locked, existing installation, collision or unresolved request |
| 9 | Incomplete inventory, uncertain diagnosis, invalid evidence or unverified upload |
| 130 | Local firmware cancellation |

Never treat a transport acknowledgement, a mock test, a screenshot alone or an
emulator result as request-correlated physical execution. Examples here are
interfaces, not claims of hardware success.

## Deletion for agents

Program and note deletion is unattended on the verified profiles (see
[Delete programs](deletion.md)). `device send` records a creation receipt bound
to device, type, exact name and content; `device delete program|note NAME
--json` syncs backups, sends one native USB `EB`, and verifies absence
independently. No helper, Run press or evidence note is needed. This is not a
remote execution capability.

- `delete verify --operation-id ID --json` is read-only recovery. Never retry an
  uncertain deletion.
- `delete cleanup --operation-id ID --json` removes only archived artifacts of
  a confirmed operation.
- `--manual-run` keeps the old one-Run helper workflow; `--prepare-only` uploads
  only and never deletes or injects keys.
- Noninteractive deletion refuses missing ownership receipts without
  prompting.

## What a physical run would require

A future physical execution path must satisfy all of these, and none may be
bypassed by a mock success or a configuration flag:

1. A verified input and execution backend for the observed hardware and
   firmware.
2. A genuine local firmware Check first, clearly distinguished from physical
   acceptance.
3. Agent-prepared source with a fresh `ZZT_` export and catalog name.
4. The existing guarded absence checks, size checks, creation and exact source
   read-back on the same connection.
5. Screenshot-verified selection and invocation, and independent evidence that
   execution happened.
6. A known terminal result, or an explicit uncertain outcome that blocks
   another invocation.

Ordinary installed programs are never overwritten by this workflow, and nothing
is cleaned up or deleted automatically. The CLI never silently shortens source
to fit the upload limit ([Transfer limits](transfer-limits.md)).

## Research: fixed mailbox probe

`device listener fixed-mailbox-probe --json` installs one fixed-note receiver,
waits for one manual start, and tests two harmless 128-bit screenshot echoes.
It has no evaluator and enables no execution mode. `--resume ZZT_NAME` reuses
only a stopped receiver whose records and mailbox content verify. Its
same-connection note writer cannot target programs or settings and lives for
fifteen minutes. Do not run a listener as a background service.

On the recorded G1 the first update did not appear in the live grid, although
its value was read from storage afterwards. A foreground program loop and a
working USB link are not enough for unattended execution. Older receivers may
need Esc held, or the physical On/Cancel interrupt, to exit; the host never
injects a stop key or resets the calculator.

Read-only evidence, journals and screenshots stay under the ignored
`artifacts/device-debug/` folder and are never published. Background: the
[remote execution notes](../history/remote-execution.md) and the
[remote input investigation](../history/remote-input-investigation.md).
