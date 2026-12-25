# Compatibility testing

How the project measures whether the emulator behaves like a real HP Prime. Each
tool compares one thing against one reference; this page says which to use and
links to its details.

| Tool | Compares | Against | Details |
|---|---|---|---|
| `ppl compare SUITE.toml` | Program results (TOML suites in `tests/compat/cases/`) | Recorded physical-calculator evidence | [below](#ppl-compare) |
| `ppl differential` | Stateful scenarios across backends | Native, firmware and qualified physical captures | [Differential testing](differential-testing.md) |
| `ppl capture` | Evidence bundles of physical scenarios | Offline only; never opens USB | [Scenario capture](scenario-capture.md) |
| `ppl parity run` | Calculator screens, key by key, pixel for pixel | The G1 firmware engine | [Screen parity](../reference/ui-parity.md) |
| `ppl diag-parity` | Editor diagnostics | The firmware's own Check | [Diagnostic parity](diagnostic-parity.md) |
| `cargo test -p ppl-cli --test runtime_cases_native` | Native runs of the stored runtime cases (`tests/runtime`, `tests/runtime-m14`) | Results recorded from the G1 firmware | [below](#stored-runtime-cases-on-native) |
| `ppl test` | Generated corpora, resumable campaigns, imported real-world programs | Native, firmware | `ppl test --help` |
| `scripts/compat/assessment.py` | A frozen, versioned assessment of the declared suites | Recorded evidence | [below](#frozen-assessment) |

None of these tools uploads programs or presses keys on a physical calculator.
Physical evidence is collected separately, with the owner's permission (see
[Hardware testing](hardware-testing.md)).

## ppl compare

```bash
ppl compare tests/compat/cases/core.toml
ppl compare tests/compat/cases/core.toml --print-program   # the device program, without a calculator
```

`ppl compare` audits stored physical evidence before comparing it: the
generated source, device profile, artifact hash, transcript and recorded
settings must all agree. Conflicting observations stay visible. Legacy TYPE and
STRING matches describe those observations only; they do not establish full
value, side-effect, interaction or feature parity.

Reports go to `.private/reports` by default and include an
`assessment-<suite>.json` file with the audit decisions and per-reference
results. Earlier snapshots are kept in the
[history](../history/README.md#compatibility).

## Stored runtime cases on Native

`tests/runtime` and `tests/runtime-m14` hold programs with the values, output,
errors and screens recorded from the G1 firmware. The firmware engine's own
suite runs them, and `runtime_cases_native` runs the same cases on Native:

```bash
cargo test -p ppl-cli --test runtime_cases_native -- --nocapture
```

`tests/runtime/native-known-differences.toml` lists the cases Native does not
meet yet, each with a reason. A case that is not listed must pass, and a
listed case that passes fails the test until its entry is removed. Screens are
compared only when `PRIME_TEST_FACTORY_A` names the firmware's files, because
they need HP's fonts. The CAS cases need `PPL_CAS_HELPER`.

## Frozen assessment

To freeze the broader declared suite and reproduce its offline assessment:

```bash
cargo build -p ppl-compat --example assess
python3 scripts/compat/assessment.py --freeze \
  --out artifacts/g1-assessment \
  --assessor ../.cache/prime-emulator-target-compact/debug/examples/assess
```

This writes a versioned manifest, results per engine and category, and
`report.html`. Generated probes are reported separately from curated cases.
Physical references that are missing stay unmeasured even when local execution
succeeds.

Local firmware reliability trials use
`scripts/compat/firmware_reliability.py --help`. Every attempt keeps its output
and guest artifacts, failures included.
