# F-keys in Cmdr (frontend): details

Must-knows: `CLAUDE.md`. Backend mechanism, crash safety, and known limits: `src-tauri/src/fkey_mode/DETAILS.md`.

## Decision: one toast for new and existing users, ❌ not an onboarding row

- The question only exists on a Mac whose F-row sends media keys, and the onboarding wizard's optional step is a fixed
  card of switches that default ON. A row defaulting on would flip the keyboard without a real answer; one defaulting
  off would break that step's "turn things off with context" pattern.
- The nudge gates already re-run when the wizard completes (`handleWizardComplete` → `maybeOfferNudges`), so a new user
  sees this toast the moment they land in the explorer, and an existing user on the first launch after the upgrade. One
  code path, one copy, one funnel (`function_keys_offered` → `function_keys_answered`).
- Decision/Why no settings migration for upgraders: a new key is additive, and "not asked yet" is the empty ledger stamp
  every install already reads.

## Decision: off until answered

`keyboard.standardFunctionKeys` defaults to `false`. Switching a machine-wide input behavior, even temporarily, is the
person's call; the prompt asks, and the Settings row is always there.

## The copy

- Title: the question, naming the keys (`F1, F2`) because "function keys" alone is jargon to many.
- Body: two beats, what the keys do today (brightness and volume unless Fn) and the offer's scope (only while in Cmdr,
  back when you leave). It must never suggest System Settings changes, because it doesn't.
- Note: Fn still gives brightness and volume inside Cmdr, and where to change it later.
- English only; translators take it from the `@key` descriptions (`docs/guides/i18n-translation.md`).
