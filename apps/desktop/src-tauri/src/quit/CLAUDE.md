# Quit gate

The backend owns the decision to exit. Quitting with work in flight asks the user, counts down on a Rust timer, then
stops everything and exits inside a hard budget.

## Module map

- `mod.rs`: `QuitGate` (phase machine + deadline thread), `blocks_quit` (the policy), `tear_down_and_exit` (the
  ordering), `TauriQuitHost` (the real outside world), the `quit-requested` and `quit-called-off` events.
- `commands.rs`: `quit_confirm` / `quit_cancel`, both thin, both returning the gate's `QuitAnswer`; `relaunch_app`.
  `quit_app` (Cmdr's own Quit where no app menu owns it: Windows and Linux) is in `../app_lifecycle.rs`.
- `platform/`: the OS asking Cmdr to quit. macOS: `applicationShouldTerminate:`; elsewhere nothing asks.
- `relaunch.rs`: Restart (update toast, onboarding): quit, then a detached waiter reopens the bundle.
- Frontend counterpart: `apps/desktop/src/lib/quit/CLAUDE.md`. MCP surface (the `quit` tool and the two answers):
  `crates/cmdr-tools/src/actions/quit.rs`.

## Must-knows

- **The countdown is Rust's; the dialog only displays it.** A frontend `setInterval` never fires in a wedged webview,
  and a wedged UI is a likely reason someone is quitting. ❌ Never move the authority to the frontend. Pinned by
  `tests::the_deadline_fires_when_the_frontend_never_answers`.
- **It runs on a dedicated OS thread, not a tokio task**, so a saturated runtime can't delay the one timer whose job is
  firing when other things are stuck.
- ❗ **On macOS, ⌘Q, the app menu, the Dock, a quit Apple event, and a logout are no `ExitRequested`**: `terminate:`
  goes straight to `RunEvent::Exit`. AppKit asks `platform/macos.rs` first, which asks the gate
  (`app_lifecycle::on_os_quit`). A logout told "later" is always owed a reply: `DETAILS.md` § "When macOS asks".
- **Every other way out routes here too**: `RunEvent::ExitRequested` (every `AppHandle::exit`) and the main window's `CloseRequested`, which must `api.prevent_close()` when the gate holds — a
  closed main window takes the dialog with it. `CloseRequested`, `quit_app`, and background mode's Quit share ONE function,
  `app_lifecycle::quit_through_gate`, ❌ never a second exit path. ❌ Don't tear down AI / MCP / mDNS before asking: a "Keep working" leaves
  the app running. **❌ Never `AppHandle::exit` past the gate**: the MCP `quit` tool did, and an agent killed a running
  transfer unasked.
- **`confirm` / `cancel` report what they DID** (`QuitAnswer`), because an answer can arrive after the deadline claimed
  the decision and the caller may not be the window watching the dialog. `cancel` also emits `quit-called-off`, or an answer
  over MCP would leave the prompt counting.
- **`Phase::Quitting` is load-bearing.** The teardown ends in `AppHandle::exit(0)`, which comes straight back as
  `ExitRequested`; without the phase the gate would prompt again over the operations it just aborted, forever.
- **Restart is `relaunch.rs`'s `relaunch_app`, through the gate like ⌘Q.** Clippy bans `AppHandle::restart` and
  `request_restart`, whose `open -n` doubles the Dock icon (#1037). It can't tell a wrong `tauri::process::restart`:
  ❌ only in `RunEvent::Exit`, past the gate. A Tauri restart (`RESTART_EXIT_CODE`, the dev and
  non-macOS fallback) skips the gate, since Tauri ignores `prevent_exit` there.
  ❌ Never pass `std::env::args_os()` on: `app.env()` holds what a restart may repeat (`../shell_open/restart_args.rs`). `DETAILS.md` § Relaunch.
- **Both matches in `blocks_quit` are exhaustive**, so a new operation type or status has to declare its side.
- **"Don't quit" deletes the countdown, it doesn't defer it**: a snooze would still kill the transfer.
- **Unsent edits of servers' files hold the quit too** (`QuitRequested::unsent_edits`): quitting keeps them, so ❌ never
  say they'd be lost. A running save isn't in `operations`. "Upload and quit" stays `Waiting`, `UPLOADS` at most.
- **The teardown's order is the contract**: keep the edits → cooperative cancel (no rollback) → wait up to `DRAIN` → tier-2 abort →
  fence the temp ledger → exit. Total budget from decision to process gone is **2 s**, `COUNTDOWN` is 15 s.

Architecture, the budget's arithmetic, and why 15 s: `DETAILS.md`.
