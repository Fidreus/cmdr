# Standard F-keys while active (`fkey_mode/`)

While Cmdr is the active app and `keyboard.standardFunctionKeys` is on, the live F-key mode (IOKit's `HIDFKeyMode`)
goes to standard F-keys; it goes back the moment Cmdr deactivates, quits, or dies (#1932). macOS only: the other arms
answer "nothing here". The prompt and the Settings row live in the frontend (`apps/desktop/src/lib/function-keys/`).

## Module map

- **`controller.rs`**: the rule (`Controller`, `recover`) over three traits: `FunctionKeyHid`, `FlipLedger`,
  `RestoreGuard`. Tests: `controller_tests.rs`, all on fakes.
- **`mod.rs`**: the one `fkey-mode` worker thread that owns the controller; `start`, `set_enabled`, `users_mode`,
  `restore_on_exit`. IPC: `../commands/fkey_mode.rs`.
- **`ledger.rs`**: the flip record, `fkey-mode-flip.json` in the data dir. **`guard.rs`**: the guard process.
- **`platform/`**: IOKit read/write, `kern.bootsessionuuid`, the `NSApplication` activation observers.

## Must-knows

- ❌ **Never write the real mode from a test or a dev run you didn't mean to.** It switches the keyboard of whoever runs
  it. Every test goes through the fakes; David QAs the real thing by hand (`DETAILS.md` § Manual QA).
- **Crash safety is ordered**: guard running → record on disk → flip. ❌ Never reorder, and ❌ never flip when either
  step fails (`Step::NoGuard`, `Step::NotRecorded`). A failed restore KEEPS the record, so the guard or the next launch
  retries.
- **Three restorers, one rule** (`recover`): deactivation/quit in-process, the guard on parent death, the next launch.
  A record from another boot is dropped unwritten: a reboot reloads the person's own preference.
- **The mode is read fresh on every activation**; Cmdr flips only from media (0) and only restores a mode that still
  reads standard (1). ❌ Never cache it: the person may change System Settings while Cmdr is in the background.
- **The guard branches off at the top of `run()`** (`guard::run_if_requested`), ❌ before any setup: it must never open
  a window, a log, or the instance lock. It closes inherited descriptors for the same reason.
- **App-level activation, ❌ never window focus**: the viewer and Settings windows count as Cmdr.
- **Two Cmdrs at once** (dev plus prod) can race on a switch between them; documented, not handled (`DETAILS.md`).

Mechanism evidence, the guard's lifecycle, known limits, and the manual QA script: `DETAILS.md`. Read it before any
non-trivial work here.
