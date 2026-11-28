# RAR reading

Read-only RAR 5 and RAR 4 support (`docs/specs/rar-read-plan.md`, issue #726). Test-only so far: the fixture oracle and
the golden manifests the reader is held to.

## Module map

- `oracle_test.rs`: turns `test-fixtures/rar/` into `*.expected.json` goldens (`#[ignore]`d regenerate) and checks every
  fixture set has one (always runs). `oracle_expectations.rs`: the curated part (passwords, broken fixtures, known
  oracle gaps). `fixture_patches.rs`: the recipes behind every `patched*.rar`.

## Must-knows

- **Tests compare against the goldens, never against the tools.** CI has no `lsar`/`unar`/`rar`; only the `#[ignore]`d
  `rar_oracle_regenerate` runs them.
- **❌ Never hand-edit a golden or a `patched*.rar`.** Change the expectation or the recipe, then regenerate; the
  always-on test fails when a patched file drifts from its recipe.
- **A golden's `path` is the RAW stored name**, before `sanitize_entry_name`; tests sanitize both sides.
- **Oracle disagreements are listed, never silently picked**: an unlisted gap fails the run, and so does a listed gap
  that closed.

Schema, the provenance of every fixture, tool versions, and how to regenerate: `DETAILS.md`.
