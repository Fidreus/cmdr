# Rust backend (`src-tauri/`)

Rules for all Rust under here. Subsystem must-knows: each module's `CLAUDE.md`. Map: `docs/architecture.md`.

## Rust rules

- ❌ No `eprintln!` / `println!` / `dbg!`: they bypass the logger, and clippy denies them. Use
  `log::{debug,info,warn,error}!` with a scoped `target:` (`src/logging/CLAUDE.md`).
- ❌ A failed std `Mutex` / `RwLock` acquisition has three answers: `*_ignore_poison()` (recover),
  `.expect("…poison…<why>")` (abort), or an `Err` upward. A bare `.unwrap()` aborts the app; dropping it silently
  (`if let Ok(g) = …`, `.ok()`) leaves a watcher dead or a list empty. Enforced by `lock-poison`; policy in
  `crate::ignore_poison`.
- ❌ No bare `.unwrap()` in production. Handle the error (`?` / `ok_or` / `match`), or `.expect("<concrete why it can't
  fail>")`. Enforced by `clippy::unwrap_used`; `#[test]` fns are exempt, test *helper* fns outside one aren't.
- ❌ Don't drop a typed answer: a `()`-returning fn discarding a delegate's `bool` or outcome enum leaves the IPC
  command or MCP tool above it inventing a success. Return it (the `PauseOutcome` pattern) or justify the drop with
  `// allowed-discarded-outcome: <why>`. Enforced by `discarded-outcome`.
- ❌ No `anyhow`: errors are typed enums carrying actionable data. Derive `Display` + `Error` with `thiserror`;
  `write_plain` (`ErrorLogText`) types keep manual impls. ❗ `#[from]`, `#[source]`, a `source` field, and
  `#[error(transparent)]` change `source()`, which chain walkers read.
- ❌ In a Rust test, never hand-roll a poll loop, a fixed sleep, or a constant-path fixture dir: all three pass silently
  or collide. `crate::test_support` replaces them (`wait_until`, `wait_until_async`, `TestDir`). Rules:
  `docs/testing.md`.
- ❌ Never build with raw `cargo build` (white screen, no embedded frontend). Use `pnpm tauri build`
  (`../scripts/CLAUDE.md`).
- ❌ Every `unsafe {}` block and `unsafe impl` needs a `// SAFETY:` comment above it naming the concrete invariant that
  makes THAT site sound, ❌ never a blanket file exemption. Enforced by `clippy::undocumented_unsafe_blocks`.
- ❌ AppKit/Cocoa main-thread-only calls (NSWindow, NSColor, NSPasteboard, NSApplication, drag) must take or assert an
  `objc2::MainThreadMarker`, and a sync `#[tauri::command]` must NOT touch AppKit: hop via `app.run_on_main_thread()`
  and return through an `mpsc` channel (pattern: `src/clipboard/platform/macos.rs`). Exempt Apple APIs: `DETAILS.md`.

## Shared state

- ❌ No new global, and no new `get_volume_manager()`, `index()`, `listings()`, `operations()`, or `host()` outside
  `commands/` and `host_wiring/`. A function takes what it uses as an argument; state lives in a struct with one owner,
  created at launch. A launch list (`FromApp`) only at a crate's border. Enforced by `app-globals`. Example:
  `src/location/last_roots.rs`; more: `DETAILS.md` § "Shared state is handed in".

## Tauri commands and capabilities

- ❌ Tauri APIs fail silently without permission. Calling a new one from a window means adding that permission to the
  window's `src-tauri/capabilities/{default,settings,viewer}.json`, and `await`ing the call in try/catch so failures
  surface. More [here](capabilities/CLAUDE.md).
- Check the FDA gate before reading TCC-protected paths (`~/Downloads`, `~/Documents`) or calling `NSWorkspace` icon /
  LaunchServices APIs at launch: TCC popups stack up in onboarding. [Details](../src/lib/onboarding/CLAUDE.md)

## Platform constraints (filesystem and IPC)

- **Sync `#[tauri::command]` funcs block the IPC handler thread**. Every FS-touching command must be `async` with
  `blocking_with_timeout` (2 s default). `ipc_dispatch.rs` names any command holding it past 50 ms.
- **Network-mount syscalls block indefinitely.** `statfs`, `readdir`, `metadata()`, NSURL resource queries, and
  `realpath` can wait 30-120 s on a hung mount. Wrap every one; timeout tiers [here](src/commands/CLAUDE.md).
- **Two-layer timeout defense** on critical paths (volume switching, path resolution, space queries): backend
  `blocking_with_timeout` (2-15 s) plus a frontend `withTimeout` (500 ms-3 s) racing it.
- ❌ **Never use rayon for calls into macOS frameworks** (NSURL/FileProvider/NSWorkspace): the synchronous XPC
  round-trips can blow rayon's 2 MB worker stack. Use dedicated 8 MB-stack OS threads. Pattern
  [here](src/file_system/CLAUDE.md).

Architecture, flows, and decisions: `DETAILS.md`. Read it before any non-trivial work here: editing, planning,
reorganizing, or advising.
