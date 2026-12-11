# Standard F-keys while active: details

Must-knows: `CLAUDE.md`. Frontend half (prompt, Settings row): `apps/desktop/src/lib/function-keys/DETAILS.md`.

## The mechanism

- `IOHIDSystem` holds the live mode as `HIDParameters.HIDFKeyMode`: `1` standard F-keys, `0` media keys. Read from the
  registry entry at `IOService:/IOResources/IOHIDSystem`; written with `IOServiceOpen(…, kIOHIDParamConnectType)` plus
  `IOHIDSetCFTypeParameter(connect, kIOHIDFKeyModeKey, CFNumber)`. Reference implementation: `Pyroh/Fluor`
  `Fluor/Misc/FKeyManager.swift` (MIT).
- No sudo, no Accessibility, read-back matches, and an F10 press changes behavior at once (verified on macOS 27.2.1
  (26B131), Apple Silicon, hands-on, 2026-12-11, #1932).
- It doesn't touch the persisted `com.apple.keyboard.fnState` preference, so System Settings keeps showing the person's
  choice, and a reboot reloads the live mode from that preference.
- Decision/Why not capture media keys instead: that needs an active `CGEventTap` (Accessibility permission), and mapping
  media keys back to F-keys depends on the keyboard model and breaks dedicated media keys on external keyboards.

## The flow

1. `lib.rs` setup calls `start(app, settings.standard_function_keys)` on the main thread. The worker thread first runs
   `recover` (a record left by a crashed session), then takes messages in order. `platform::observe_activation`
   installs `NSApplicationDidBecomeActive` / `DidResignActive` observers on the DEFAULT center and reports the current
   state once.
2. Each activation: `Controller::set_active(true)` reads the mode fresh. Media → ensure the guard runs → write the
   record → write standard. Anything else (already standard, unreadable) leaves it alone.
3. Each deactivation: if Cmdr flipped, read the mode; still standard → write media; then delete the record. An
   unreadable mode (or a refused write) keeps the record and the flipped state, so the next deactivation, the guard,
   or the next launch retries; `recover` does the same. Unreadable is no evidence anyone put it back.
4. The setting arrives through `settings-applier.ts` → `set_standard_function_keys` → `set_enabled`, which applies at
   once (flip if active, restore if flipped).
5. `RunEvent::Exit` calls `restore_on_exit`, which waits up to 1.5 s for the worker's `shut_down` (restore, then refuse
   every later flip, since AppKit can still deliver an activation on the way out).

## The guard process

- Decision/Why a process and not only the next-launch restore: a crash with no relaunch would leave the person's
  keyboard changed indefinitely, and "the user's settings must never be left changed" is principle 1.
- Spawned lazily on the first flip of a session (`ProcessGuard::ensure_running`), so someone with the setting off never
  pays for it. It's Cmdr's own binary with `--cmdr-fkey-mode-guard <record path>`, its own process group (a Ctrl-C on
  a dev terminal must not take it down too), stdin a pipe whose only write end Cmdr holds.
- The kernel closes that write end however Cmdr ends, `kill -9` included, so EOF on stdin means "Cmdr is gone". The
  guard then runs the same `recover`: a record still on disk means Cmdr didn't restore. A graceful quit restored and
  deleted the record first, so the guard exits having done nothing.
- `ensure_running` re-checks the child with `try_wait` on every flip and starts a new one if it died.
- Rust opens its descriptors close-on-exec, so the pipe's write end doesn't leak into Cmdr's other children (which
  would keep the guard waiting after Cmdr died). The guard also closes every inherited descriptor past stdio, so a
  framework's non-close-on-exec descriptor (a lock file) can't outlive Cmdr inside it.
- Its exit after `recover` isn't logged: the guard has no logger, and Cmdr's log file belongs to Cmdr.

## The record

- `fkey-mode-flip.json` in the data dir: `{"restoreTo":"media","bootSession":"<kern.bootsessionuuid>"}`. The format is
  pinned by a test, since a guard spawned by the build before an update reads what the new build wrote.
- Written durably (temp, fsync, rename) BEFORE the flip. A garbled file reads as no record: it can't say what to
  restore, and a guess could override the person.
- A record whose boot id differs from the current one is dropped without a write. An unreadable boot id counts as the
  same boot: restoring is the safe side.
- Each instance has its own data dir, so dev and prod each keep their own record.

## Known limits

- Only keyboards whose Fn macOS handles: Apple keyboards and the MacBook built-in. A third-party keyboard that does Fn in
  its own firmware ignores the mode.
- While flipped, Fn plus an F-key in Cmdr gives the media key (the mode inverts Fn, it doesn't remove it). The prompt and
  the setting's description say so.
- Touch Bar Macs also have macOS's own per-app "show F-keys" list in System Settings › Keyboard; the two don't
  interact.
- Two Cmdrs running at once (dev plus prod) can race: the activating one may read the other's flip as "already
  standard" before the other restores, then neither holds it. Rare, and only between two instances; not handled.
- If the person changes the System Settings toggle while Cmdr is active and flipped (only possible through a script,
  since opening System Settings deactivates Cmdr first), the restore writes media over it.

## Manual QA (David)

On a Mac whose F-row sends media keys (System Settings › Keyboard › "Use F1, F2, etc. keys as standard function keys"
off):

1. Turn the setting on (prompt or Settings › Keyboard shortcuts). In Cmdr, F10 should not change the volume; in another
   app it should.
2. Switch to Cmdr's viewer or Settings window: still F-keys.
3. ⌘Q: media keys back. Relaunch, Restart from the update toast: same.
4. `kill -9 <Cmdr pid>`: media keys back within a moment (the guard). `ps` should show no leftover guard.
5. Flip, then `kill -9` both Cmdr and the guard (`pkill -9 -f Cmdr`): media keys come back on the next launch.
6. With the System Settings toggle ON: the prompt never shows, and nothing changes on activation.
