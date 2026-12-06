# Synchronize folders dialog

The ⌘S dialog (Ctrl+Shift+S off macOS) over the backend session in `src-tauri/src/sync/` (its `CLAUDE.md` is the IPC
contract) and `crates/cmdr-sync` (verdicts, plans, guards, the view). Opened through `sync-trigger.svelte.ts`, mounted
in `routes/(main)/+page.svelte`.

- `SyncDialog.svelte` the dialog (options, show filters, status, the two steps, footer); `SyncGrid.svelte` the treegrid;
  `SyncReview.svelte` the review step; `SyncProfilesControl.svelte` the Profiles button, menu, and popover.
- `sync-state.svelte.ts` the session; `sync-grid.svelte.ts` the paged rows, cursor, and selection.
- Pure: `sync-labels.ts` (every word and glyph), `sync-keys.ts` (keys to intents), `name-filter.ts` (TC filter text),
  `sync-request.ts` (⌘S to a request), `sync-ask.ts` (the `mcp-sync` payload), `profile-menu.ts`, `row-menu.ts`.

## Must-knows

- **The backend decides, the dialog asks.** Verdicts, which rows show, folder open state, what each mode may do, and the
  guards are the session's. A row key sends `sync_set_action` per row and words the typed `ActionRefusal`; ❌ never
  pre-filter actions by mode in TS. What an arrow click cycles through is the row's `choices`, why it's `?` its
  `undecidedReason`. A pick may switch the mode (`modeChanged`): the control follows, ❌ never re-sends it.
- **Every key is a fixed registry command** in `Main window/Synchronize folders`, whose scope chain skips `Main window`
  (like the Search dialog's): ⌘R, ⌘U, ⌘1–⌘6, ⌘→ / ⌘← shadow the panes' keys while the modal is up. `grid` keys (Space,
  ⌫, R, F3…) only from the list, so a text field keeps its own. ❌ No raw key tests.
- **F2, ⌘S, and ⌘A are also menu accelerators** (File > Rename, File > Synchronize folders, Select all): the dialog
  claims all three menu roads, F2 and ⌘S through a key-road echo so one press acts once.
- **Selection is visible indexes**; any new view (filters, a folder opened, a re-compare) clears it.
- **Compare only opens first** for a person (the safe start); a tool's `propose_sync` brings its own mode, merged over
  the defaults. Start names `agentEdited` when the person changed an agent's proposal.
- **Start hands over and closes**: the operation id goes to `foregroundOperation` after the dialog is gone.

Layout, key table, data flow, and decisions: `DETAILS.md`.
