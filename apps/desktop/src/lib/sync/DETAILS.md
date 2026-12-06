# Synchronize folders dialog: details

Phase 1 of #871. The comparison, plan, guards, and view are `crates/cmdr-sync/DETAILS.md`; the session and its IPC are
`apps/desktop/src-tauri/src/sync/DETAILS.md`; the run itself is the write engine's.

## Opening

1. ⌘S, File > Synchronize folders…, or the palette dispatch `file.synchronizeFolders`. The handler
   (`routes/(main)/command-handlers/file-handlers.ts`) asks `resolveSyncRequest` for both panes' `{ volumeId, path }`
   and refuses with a toast when a pane shows no folder (the Servers list, a share list, search results). An archive,
   the `.git` portal, or a restic snapshot is a folder: the walk reads it and the review's guard refuses writing there.
2. The `propose_sync` agent tool emits `mcp-sync` (`apps/desktop/src-tauri/src/tools/actions/sync.rs`);
   `mcp-listeners.ts` validate-parses it (`sync-ask.ts` plus `parseStartedBy`) and dispatches the same command with the
   prefill and its round trip, answered by `answeringDialogOpen`. The tool then waits for
   `SoftDialogAppeared('synchronize-folders')`.
3. `openSyncDialog` puts the request in `syncDialogState`; the page mounts `SyncDialog` inside its `DialogBoundary`.

## The session (`sync-state.svelte.ts`)

- `open()` sends `sync_open` and waits (`sync_wait_ready`); walk progress events fill the status line. A side the
  backend can't read ends in `failed`, shown in the list's place. A later problem is a `notice` above the list.
- Options apply at once: `sync_set_options` (a running job is cancelled first, an older answer dropped). The filter
  field waits `FILTER_DEBOUNCE_MS`. Compare by content runs the content pass by itself once the walk lands.
- Compare again, swapping sides, and loading a profile with other folders open a fresh session (the old one is cancelled
  and closed). Show filters go through `sync_set_filters`; a fresh session sends them if they aren't the default
  "everything".
- A row key resolves each target row's action (`actionFor`: delete picks the side that has the entry, or the right in a
  mirror; reverse flips a copy, and turns a delete into a copy of what it would have deleted; cycle takes the lead row's
  next `choices` entry for every target, and its plan's own action as a reset), sends it with the comparison generation
  its row's page carried (`grid.generationOf`), collects the first refusal, then reloads the rows in view and the
  review.
- **A pick can switch the mode** (the backend's rule: `crates/cmdr-sync/DETAILS.md` § "Picking across modes"). An answer
  with `modeChanged` carries the new mode and generation: the mode control follows it (❌ never a `sync_set_options`
  back, which would re-plan the person's changes away), the rest of the selection goes out under the new generation (row
  ids name the same pairs), and the line above the list says what changed with the new plan's counts (`modeNote`,
  `sync.modeSwitched`, secondary tone, read aloud with the action). A switch that would drop the person's changes comes
  back as `modeConflictsWithYourChoices`, worded like any refusal. Start still goes through the review. A `staleRows`
  answer, or a row from another comparison than the first, stops the loop: the dialog rereads the counts, rows, and
  review and says the rest weren't changed (`sync.problem.staleRows`).
- A folder holding what the list doesn't show (`SyncEntry.holdsUnlisted`) says so in its row's words and the action's
  tooltip (`sync.row.holdsUnlisted`): a sync keeps it.
- View (F3 / ⇧F3) builds the path from the rows above (the ancestors of a visible row are visible), per side, since a
  folded pair can differ in case.
- Compare by content (=, or the row menu) opens the compare window (`#lib/file-compare`'s `openCompareWindow`) on the
  cursor row's two files: `compareInputsOf` builds each side's path the way View does, with that side's own volume. A
  row without a file on each side says so (`sync.compareByContent.needsTwoFiles`). Decision/Why = and not the panes'
  ⇧F3: here ⇧F3 views the right file, and = reads as "compare the two".

## The grid (`SyncGrid.svelte`, `sync-grid.svelte.ts`)

Columns: Name, Size, Modified | action | Modified, Size, Name, headers read as "Left name" etc. Folder rows are grey
bars (`--color-bg-tertiary`); the disclosure sits in the left name. The action glyph: → ← copy (accent), × delete
leaning to its side (danger, and that side's name struck through), = equal, · nothing or skip, ? undecided (warning). A
dot in the arrow cell marks a row the person changed. The newer or only side's name reads at full strength, the other
secondary; a type conflict or unknown pair is warning-toned. A screen reader hears each row's names, then the verdict,
the action, and the marks (`rowWords`), so color is never the only cue.

- `aria-setsize` / `aria-posinset` are counted from the rows held, since `SyncRow` carries no sibling counts.
- **The arrow is a button where the row has something to pick** (`choices.length > 1`): a click moves the row to its
  next choice, as C does. Out of the tab order (the treegrid holds focus; `ColumnList` hands focus back from a cell
  control), named "Change the action, now: …". Decision/Why a click on a SELECTED row's arrow acts on the whole
  selection and keeps it, with the clicked row leading: that's the right-click menu's rule, and the row keys'. On an
  unselected row the row takes the cursor first; ⇧ and ⌘ clicks only select, as anywhere on the row.
- **The arrow's tooltip** is a line each: the action, why it's undecided (`undecidedReason`, worded by `undecidedText`),
  why a folder stays, and what a click does with C beside it. The reason is in the row's screen-reader words too.
- Right-click opens the row keys as a house `Menu` (`row-menu.ts`; the decision is in its header). Compare by content is
  there only on a row with a file on each side (`isFilePair`: not a folder, a link, or a one-sided row), equal or not.
- A click's modifiers are read in the capture phase before `ColumnList` reports the cursor move: ⇧ extends from the
  anchor, ⌘ (Ctrl) toggles one row.

## Keys

All fixed (`#lib/commands/sources/synchronize-folders.ts`). macOS / Windows and Linux:

| Command                            | macOS     | Windows, Linux   | Heard           |
| ---------------------------------- | --------- | ---------------- | --------------- |
| Copy from left to right            | ⌘→        | Ctrl+→           | list            |
| Copy from right to left            | ⌘←        | Ctrl+←           | list            |
| Delete the file                    | F8, ⌘⌫    | F8, Delete       | list            |
| Skip or plan again                 | Space     | Space            | list            |
| Go back to the planned action      | ⌫         | Backspace        | list            |
| Reverse the direction              | R         | R                | list            |
| Change the action (the next one)   | C         | C                | list            |
| View the left / right file         | F3 / ⇧F3  | F3 / Shift+F3    | list            |
| Compare by content                 | =         | =                | list            |
| Select up / down, select all       | ⇧↑ ⇧↓, ⌘A | Shift+↑↓, Ctrl+A | list            |
| Show → = ≠ ←, both sides, one side | ⌘1–⌘6     | Ctrl+1–6         | anywhere        |
| Compare again                      | ⌘R        | Ctrl+R           | anywhere        |
| Swap the two sides                 | ⌘U        | Ctrl+U           | anywhere        |
| Profiles menu / save a profile     | F2 / ⌘S   | F2 / Ctrl+S      | anywhere        |
| Review the changes                 | ⌘↩        | Ctrl+Enter       | anywhere        |
| Start                              | ↩         | Enter            | the review step |

← → open, shut, and step through folders (`#lib/ui/tree-cursor.ts`); ↑ ↓ PageUp PageDown Home End are the list's. Escape
on the review step goes back to the list; on the list it closes. Decision/Why the scope skips `Main window`: the dialog
is modal and owns the keyboard, so ⌘R ("compare again") and ⌘U ("swap sides") echo what those keys do in the panes, and
⌘1–⌘6 mirror the Search dialog's ⌘1–⌘3. Decision/Why ⌘S opens the dialog: free in the panes on the Mac; off it Ctrl+S is
the quick filter (TC's key), so Ctrl+Shift+S (`docs/notes/windows-port/keymap-decisions.md`).

## The review step (`SyncReview.svelte`)

`sync_summary`'s groups, empty ones left out: older files replacing newer ones first, then overwrites, copies to the
right and left, then per side the soft deletes (the Trash, or set aside in `.cmdr-sync/` when `sync.noTrashTarget` says
so) and the permanent ones with their note. Guard refusals stand on top (`role="alert"`) and keep Start disabled;
warnings the groups don't already say (S3 dates, unreadable folders) follow. Start calls `sync_start` with
`fileOperations.progressUpdateInterval`; a guard refusal there updates the list in place, and a `reviewChanged` answer
(a side's trash, writability, route, or a setting changed since) swaps in the new review and stays on the review step
with `sync.problem.reviewChanged`, never starting.

## Profiles

`SyncProfilesControl.svelte` mirrors the Multi-rename sheet's `PresetsControl` over `sync-profiles.json`: a profile
saves both folders, the mode, and the options. Loading one with other folders opens a fresh session on them.

## What the backend doesn't answer yet

- Sibling counts on `SyncRow` (`aria-setsize` / `aria-posinset` are estimated from the rows held).
- A row's path (`pathOf` walks the rows above, paging as needed).
- One action for many rows: a selection sends `sync_set_action` per row.
- A one-pair content comparison: `sync_compare_contents` settles every pending pair at once.

## Tests

`sync-state.svelte.test.ts` (the session against a mocked IPC), the pure modules' own tests, `SyncDialog.a11y.test.ts`
(the list and review steps under axe), and `routes/(main)/mcp-listeners.test.ts` (`mcp-sync`).
