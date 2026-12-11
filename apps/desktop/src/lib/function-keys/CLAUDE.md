# F-keys in Cmdr (frontend)

The once-ever offer "use F1, F2, and the rest as F-keys in Cmdr?" on a Mac whose F-row sends media keys. Flipping and
restoring the keyboard is all Rust (`src-tauri/src/fkey_mode/CLAUDE.md`); the switch is a hand-rendered row on
`#lib/settings/sections/KeyboardShortcutsSection.svelte` (`keyboard.standardFunctionKeys`).

## Module map

- **`should-show-function-keys-nudge.ts`**: pure. The shared half is `#lib/nudges/` (kind `fKeyMode`).
- **`function-keys-nudge.ts`** raises the toast and stamps the ledger; **`function-keys-nudge-answer.ts`** holds the
  three exits; **`FunctionKeysNudgeToastContent.svelte`** is the copy over `#lib/nudges/NudgeToastContent.svelte`. The
  gate is `routes/(main)/startup-gates.ts::maybeOfferStandardFunctionKeys`, first in `maybeOfferNudges`.

## Must-knows

- **Only `media` speaks up**: `standard` has nothing to fix, `unknown` (another OS, no answer) nothing to deliver. The
  mode comes from `getFunctionKeyMode`, the person's OWN mode: Rust answers `media` while it holds the keys flipped.
- **No launch-day threshold, on purpose**: F3–F8 are how Cmdr works from minute one. A new user meets it when the wizard
  closes (the gates' re-attempt), an upgrader on the first launch after the update. It still obeys the shared cooldown.
- **Yes writes the setting, ❌ never calls the backend itself**: the applier pushes `keyboard.standardFunctionKeys`, so
  Settings, MCP, and the prompt share one road.
- **The ledger is stamped when the toast is RAISED**, same rule as every nudge.
- ❌ **Never shorten the kind to a name ending in `Keys`**: the message-key scanner reads any `*Keys:` property holding
  a dotted string as a catalog key (`scripts/gen-message-keys-lib.ts`), which is why it's `fKeyMode`.

Why a toast and not an onboarding row, and the copy's beats: `DETAILS.md`.
