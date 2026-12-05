# Synchronize folders host: details

The comparison, plan, guards, profiles' list rules, and grid are `crates/cmdr-sync/DETAILS.md`; the run (its steps,
per-item re-check, queue row, progress) is the write engine's (`crates/cmdr-operations`). This doc covers what the app
adds between them.

## Data flow

1. `sync_open` resolves each side through the volume manager (`session::resolve_side`: the volume that lists the
   folder, an archive's when one serves it, and the route) and opens a session. It answers the id at once; the walk
   runs on and sends `SyncWalkProgress`.
2. `sync_wait_ready` waits for the job and answers `SyncReady`: the grid's size and counts and the review.
3. The grid (`sync_get_rows`, `sync_set_expanded`, `sync_set_filters`) and actions (`sync_set_action`,
   `sync_reset_action`) work on the comparison in memory.
4. `sync_set_options` re-walks, re-classifies, or re-plans (below); `sync_compare_contents` settles every
   `ContentPending` pair, sending `SyncContentProgress`.
5. `sync_summary` is the confirmation (`SyncReview`); `sync_start` checks the guards again, binds the sources, and hands
   a `SyncRun` to `Operations::start_sync`. From there the run is an ordinary operation.

## Sessions

`session.rs` (contract: its module docs).

- **A job runs outside the session's lock** and swaps its `Compared` (trees, rows, view) in when it lands, so the grid
  stays readable while a re-walk runs and a cancel costs nothing already shown. Readiness is a `watch` channel carrying
  the job's sequence number and outcome; a command that started a job waits for that number, not for "idle".
- **Decision/Why the work is spawned, not awaited in the command**: Tauri drops a command's future when the webview
  goes, and the walk's reads must never be dropped mid-flight (`crates/cmdr-sync/DETAILS.md` § "The walk"). The task
  lives on Tauri's runtime (`app.rs`, the same `LazyLock` shape as `multi_rename/DETAILS.md` § "The app's engine").
- **What `set_options` redoes**: a change to Subfolders or hidden files (or no comparison yet) re-walks; another option
  re-classifies the trees in hand off the async workers (`spawn_blocking`); a mode alone re-plans in place. Every plan is
  followed by `reserve_set_aside` and a view refresh. The show filters survive a re-compare; row ids don't (a new view).
- **At most `MAX_SESSIONS` (four)**: the dialog is modal, so one is the norm; the spare cover a reopen while the last
  close is in flight. Opening past the cap closes the oldest and cancels its job. The main window's close ends all
  (`app_lifecycle.rs`).
- **The content pass keeps what it settled when cancelled**, and refreshes the grid before each progress event (at most
  every 250 ms), so a window asked for after an event shows the settled rows.

## The review

`review` reads each side's facts now (`facts.rs`) and the settings as given, then runs `plan::summarize` and
`guards::check`. Decision/Why read at each review, not at open: the guards exist to catch the world changing under a
plan (a share that went read-only, a drive swapped), and the confirmation is the last look the person gets.

- **Writable**: `Volume` write access with a five-second wait. A slow answer counts as writable: the engine asks again
  at the start and refuses then, so a slow answer costs a later refusal, never a write.
- **Where deletes go** (`SyncDeleteVia`): the OS trash on a volume with a local path (the rule the engine's start
  refuses by); elsewhere `sync.noTrashTarget` picks deleting for good or setting aside into the dated folder. A set-aside
  delete counts in the summary's trash group (it can be taken back) and gets no permanent-delete warning.
- **The removal limit** is `sync.maxRemovalPercent` (`apps/desktop/src-tauri/src/settings/sync.rs`; 100 turns it off). An unknown stored value reads
  as the default, the safer side.

## From plan to run

`steps.rs` (contract: its module docs).

- **Drafts first, sources bound last.** `draft` turns the rows into copies and deletes with no I/O; `bind_sources` then
  fingerprints each copy's source in its own task. A local source gets a fresh stat held to the walked node (the
  engine's `Local` fingerprint needs the file id and nanosecond time, which a listing doesn't carry); elsewhere the
  walked node itself is the `Remote` fingerprint, so the engine's own re-check compares against the review at no extra
  round trip per file. A copy that changed or left is dropped with its replacement delete and counted
  (`changedSinceComparison`).
- **Decision/Why not copy what's there now**: the person approved a specific file. Copying a newer one they never saw
  over the other side is the silent overwrite the review exists to prevent.
- **A folder acts as one recursive step only when `plan::acts_whole` says so**; otherwise row by row. A type replacement
  is two steps (delete the old entry, copy expecting the place empty); one that can't be whole (a file onto a folder the
  person kept part of) is held back and counted (`heldBack`).
- **The set-aside folder** is `.cmdr-sync/deleted/<YYYY-MM-DD HHmmss>` under the side's root, stamped at start in the
  machine's offset: it sorts, reads, and takes no `:` (every filesystem accepts it). `reserve_set_aside` keeps the
  comparison off it, since a mirror would otherwise delete it or move it into itself; a row under it answers
  `setAsideFolder` to `sync_set_action`.
- **Space**: the run refuses a shortfall (`space_shortfall` default); the engine's `SpaceShortfall` isn't public yet,
  so there's no "copy anyway".

## Profiles

`profile_store.rs`: `sync-profiles.json` in the app data dir, `_schemaVersion` 1, the same shape as the multi-rename
presets file (two locks never held at once, one durable temp+rename write per change). An unreadable or unknown-version
file is set aside through `state_recovery` (`StateFile::SyncProfiles`, its toast `stateRecovery.syncProfiles.title`),
never saved over. The list rules (cap, name clash, moves) are `cmdr_sync::profiles`.

## IPC

`apps/desktop/src-tauri/src/commands/sync.rs`, every error `SyncError` (typed; the dialog words it). No total deadline: the long work is the
session's own task and each listing and read carries its own stall limit; a frontend that stops waiting calls
`sync_cancel`. The grid commands are `async` though in-memory, since a filter change re-reads every row.

## The agent's tools

`compare_folders` reads through `oneshot.rs` (`compare_once`): the SAME walk (`walk::walk_trees`) and `classify` a dialog
session's job runs, with no session kept, under a time budget (past it: `TimedOut`, never a partial comparison) and the
caller's cancel. A tool shouldn't hold a session: nobody would close it. `propose_sync` only opens the dialog; the shape of
both tools is `apps/desktop/src-tauri/src/tools/DETAILS.md` § "Adding a tool".

## Tests

- `session_test`: sessions over real temp dirs: the grid and review, filters, actions and typed refusals, option
  rework, the content pass and its cancel, per-side open errors, the guards and both settings, walk progress, and
  close and eviction.
- `run_test`: starts through the write engine on a real disk: a mirror, set-aside deletes, a skipped row, a target or
  source changed after the comparison, and a plan with nothing to do.
- `apps/desktop/src-tauri/src/tools/actions/compare_test.rs` covers `oneshot.rs` through the tool (counts, budget, cancel).
- `steps_test`: drafting and the set-aside reserve. `profile_store_test`: the file, its envelope, and recovery.
- `apps/desktop/src-tauri/src/settings/sync.rs`'s own tests pin the parse defaults.
