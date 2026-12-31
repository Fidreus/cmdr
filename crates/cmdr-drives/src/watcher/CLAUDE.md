# Listing watches

One change watch per open listing the OS can watch (`ListingWatches`), armed on open and dropped on close.

- `../watcher.rs`: arming, rebasing, incremental or full re-read. `fsevents.rs` (macOS), `notify_stream.rs` (elsewhere),
  `release.rs` (letting go for a write or a leaving drive), `rereads.rs` (full re-reads).

## Must-knows

- ❌ Never `tokio::spawn` from a watcher OS thread (no reactor: it panics). Use the host's runtime.
- Arm with `start_watching_detached`, ❌ never `start_watching` (p90 653 ms inline); `arm_missed_a_change` (mtime) gates
  the catch-up re-read, ❌ never an unconditional one.
- A watch's full re-read goes through `reread_soon`, ❌ never a spawn of its own: a burst of them once took every
  runtime worker, and a Cancel waited 3.5 s. § "One re-read at a time".
- Rebase event paths (`rebase_event_path`), or firmlinks and a symlinked root drop every event.
- A `Structural` change on the ROOT re-reads; ❌ not a root `Content` change (every child change bumps its mtime).
- macOS uses `cmdr-fsevent-stream`, ❌ never `notify`: it dropped lost-history flags anchored ABOVE the folder. § "Lost
  history".
- A Windows watch blocks renames above its folder; Cmdr's writes release it (`release.rs`).
- Test builds arm no OS stream unless `watch_for_real`. § "Tests arm no OS stream".
- A re-sorted row is one `DiffChangeType::Move`, ❌ never a remove plus an add (cursor and selection ride along by
  identity). § "Reordered rows".
- **A watch on an OS-mounted network share is `WatchCoverage::ThisMachineOnly`, never `EveryWriter`** (FSEvents on
  `smbfs` sees this machine's writes only). Arm it anyway, but it must never let a delete walker or copy scan skip a
  read. `apps/desktop/src-tauri/src/file_system/volume/DETAILS.md` § "Trait capability model".

Each has its section in `DETAILS.md`. Read it before any non-trivial work here.
