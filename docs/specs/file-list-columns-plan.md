# Full view columns: toggleable, Tags, Attributes, and two new sorts

Epic: [#2129](https://github.com/getcmdr/cmdr/issues/2129). Follow-ups: tag filter and search
([#2130](https://github.com/getcmdr/cmdr/issues/2130)), named-tag writes
([#2131](https://github.com/getcmdr/cmdr/issues/2131)), drag to reorder columns
([#2132](https://github.com/getcmdr/cmdr/issues/2132)). User asks: #1150, getcmdr/cmdr-reports#169.

Status: planned, not started. Integration branch: `worktree-file-list-columns`.

## What ships

- **Toggleable columns.** The Full header's right-click menu, a new View > Columns submenu, and palette commands toggle
  four checkable rows: "Tags", "Size", "Date", "Attributes" (plain names, sentence case; "Date" because the header
  itself reads Modified, Created, or Added). Default: Size and Date on, so existing tabs don't change.
- **Per tab**, stored beside the #804 widths in tab state, persisted, inherited by new tabs.
- **Ext** stays governed by `listing.showExtensionInName`, **Git** stays automatic. Neither gets a menu row.
- **Narrow-pane fit** (auto widths only) drops Attributes, then Tags, then Date, then Ext.
- **Hiding the column you sort by keeps the sort.** No header shows the caret then; the menus still check it.
- **Tags column**: per tag, a dot (when the tag has a color) and the name; a colorless tag shows its name alone. While
  the Tags column shows, the dots leave the Name cell. While it's hidden, Name keeps its dots per `listing.showTags`.
  With neither (and no sort by tags), Cmdr reads no tags at all.
- **Attributes column**: the POSIX mode as `rw-r--r--` plus short letters for user flags (Locked, Hidden, …); on an SMB
  share with no mode, DOS letters R/H/S/A. The backend sends facts; the frontend words them.
- **New sorts** `SortColumn::Tags` and `SortColumn::Attributes`, end to end: wire words, persisted sort, View > Sort by,
  palette, the header sort menu (Full and Brief), sortable headers, and the MCP `sort` tool.
- **A pane sorted by tags shows its list only once settled**: it stays in Loading, in a new "Loading metadata…"
  sub-state with progress and ETA, until every row's tags are read. After that, a tag change re-sorts its row. Under
  other sorts a tag change moves nothing.
- **The tag sweep moves to the backend** (today the frontend pulls 500 full rows per `getFileRange` only to send their
  paths back: ~400 round trips of full rows for 200k files).
- **SMB tag reads get 2–4× faster** by spreading the sweep over the volume's extra sessions (§ "Lane D").

## Loud rules (every lane)

- ❌ **No tag I/O unless a pane wants tags.**
  `wantsTags = colorTags capability && (Tags column shows || Name shows dots || sort is Tags)`. Both the backend sweep
  and the visible-range fast path obey it.
- ❌ **First paint must not change when neither the Tags column nor the tag sort is on.** No new I/O in the listing's
  core read; the new `FileEntry` field costs at most a few bytes; the frontend still fetches visible ranges only.
- **Renderer and measurer share ONE function per cell** (`views/CLAUDE.md`): `tagsCellParts` and `attributesCellText`
  are the single sources, reached by the cell and by `measure-column-widths.ts`.
- **Facts cross IPC, words stay on the frontend.** The backend never builds `rw-r--r--` or a letter.
- ❌ **Never lose a user's tabs or widths.** Persisted-state changes parse old files and stay downgrade-safe (§
  "Persisted state").
- ❌ **Strings: English plus `@key` descriptions only.** Lane F runs the translator pass
  (`docs/guides/i18n-translation.md`). Working copy is David's to review later.
- **Typed, never string-matched** (AGENTS.md hard rule): column ids, sort words, and refusals are enums or unions.
- **Foreground only.** Each lane works in its own `isolation: "worktree"` worktree, commits, and the lead merges into
  the integration branch. Agents run `pnpm check --fast`, `pnpm check svelte-tests-related`, `pnpm check clippy` (Rust),
  and their touched Rust tests; the lead runs `pre-land` once on the integrated branch
  (`docs/guides/multi-agent-refactors.md`).

## Lanes and dependencies

- **Wave 1, in parallel**: A (Opus), B (Sonnet), C (Sonnet), D (Sonnet).
  - B's Attributes comparator arm needs C's field: B does Tags first and adds the Attributes arm last, after C merges
    into the integration branch (C is small, so it lands first).
- **Wave 2**: E (Sonnet) after A, B, and C merge. D may still be running; E doesn't touch SMB.
- **Wave 3**: F after E and D.
- **Shared files** (each lane edits only its own block; the lead resolves at merge):
  - `crates/cmdr-menu/src/{ids.rs,bar.rs,click.rs,context/popups.rs,context/click.rs}`: A adds the Columns submenu and
    the header menu's column checks; B adds the Sort by rows and the header menu's Tags/Attributes sort rows.
  - `apps/desktop/src/lib/commands/{command-ids.ts,sources/main-window.ts}`, `lib/shortcuts/menu-commands.ts`,
    `routes/(main)/explorer-api.ts`, `src/lib/intl/messages/en/{menu,commands}.json`: A adds column toggles, B adds sort
    commands. ❗ Insert each key beside its siblings (A after `viewToggleAutoColumnWidths`, B after `sort.byAdded`),
    never at the end of a JSON object or array, where both lanes would collide.
  - `apps/desktop/src/lib/app-status-store.ts`: A edits the tab parse (around `parseColumnWidthsState`), B edits
    `parseSortColumn`.
  - `apps/desktop/src/lib/ipc/bindings.ts`: regenerated (`pnpm bindings:regen`); on conflict, regenerate after merging.
  - `crates/cmdr-smb`: C edits `volume/mapping.rs` only; D edits `volume/xattrs.rs`, `volume/scan_pool.rs`, and smb2.

## The column model (lane A owns it)

Today `ResizableColumn` and `COLUMN_ORDER` are fixed, `ManualColumnWidths` has fixed fields, `PresentColumns` has four
booleans, and `fitFullListColumns` returns `{ showDate, showExt }`. Generalize to one `ColumnId`-driven model.

- **`views/full-list-column-model.ts`** (new, pure): the registry.
  - `type ColumnId = 'name' | 'git' | 'ext' | 'tags' | 'size' | 'date' | 'attributes'`.
  - `COLUMN_ORDER: readonly ColumnId[]` in that order (Tags right after Ext, where its dots used to sit; Attributes
    last).
  - `type ToggleableColumn = 'tags' | 'size' | 'date' | 'attributes'` and `TOGGLEABLE_COLUMNS` in menu order.
  - `DEFAULT_VISIBLE: ReadonlySet<ToggleableColumn> = {size, date}`.
  - `FIT_DROP_ORDER: readonly ColumnId[] = ['attributes', 'tags', 'date', 'ext']`.
  - `sortColumnOf(column: ColumnId): SortColumn | null` (`date` resolves through `dateHeaderSortColumn`, `git` → null).
  - `type VisibleColumns = ReadonlySet<ToggleableColumn>` with `parseVisibleColumns(raw: unknown): VisibleColumns`
    (absent or malformed → `DEFAULT_VISIBLE`; unknown ids dropped; an empty array is a valid "all off") and
    `serializeVisibleColumns` (array in `TOGGLEABLE_COLUMNS` order, so the JSON is stable).
- **`full-list-column-widths.ts`**: `ResizableColumn` becomes `ColumnId`; `ManualColumnWidths` becomes
  `{ name: number } & Partial<Record<Exclude<ColumnId, 'name'>, number>>`; a track with no stored width renders at its
  auto width (today's `git` rule, now for every optional track). `PresentColumns` becomes `ReadonlySet<ColumnId>`;
  `AutoColumnWidths` becomes `Record<Exclude<ColumnId, 'name'>, number>`. `layoutColumns`, `columnBorders`,
  `seedManualWidths`, `scaleWidths`, `withColumnWidth` iterate `COLUMN_ORDER` instead of naming fields.
- **`full-list-column-fit.ts`**: `fitFullListColumns` takes the wanted set (visible ∩ data-has: no Date track without
  dates, no Size without sizes, Ext unless `showExtensionInName`, Git when automatic) plus every wanted track's width,
  and returns the shown `ReadonlySet<ColumnId>`, dropping `FIT_DROP_ORDER` one by one until Name reaches its floor. Keep
  the existing rule that measurement runs on the SETTING-driven widths, never the fitted layout (the flap guard).
- **`full-list-columns.svelte.ts`**: deps gain `visible: () => VisibleColumns` and `onVisibleChange`; it exposes
  `visible`, `setVisible(column, on)`, and keeps `setAuto`. Manual mode never drops a column (today's rule), but it
  still honors visibility.
- **`full-list-column-resize.svelte.ts`**: key by `ColumnId`; `fitWidth(column)` (border double-click) reads the
  measured width for any optional track.
- **`measure-column-widths.ts`**: `computeFullListColumnWidths` returns
  `Record<Exclude<ColumnId, 'name' | 'git'>, number>`; until lane E, `tags` and `attributes` measure as 0 and their
  cells render empty (lane A ships the track machinery; lane E ships the cells). `computeFullListMinWidths` gets their
  header-label minimums.
- **`FullList.svelte`**: builds `present` from visible ∩ data-has ∩ fit, and passes visibility through. It renders the
  Tags/Attributes tracks as empty cells with `data-column` attributes, ready for lane E.

### Persisted state

- `TabState` gains `visibleColumns: VisibleColumns`; `PersistedTab` gains `visibleColumns?: ToggleableColumn[]`.
- Tabs saved before this feature have no field → `DEFAULT_VISIBLE` (Size and Date), so nothing changes for them.
- `columnWidths` keeps its key and shape. The manual parse now requires only `name` and reads every other known id as
  optional. **Downgrade-safe**: `seedManualWidths` and every commit write `ext`, `size`, and `date` too (from the auto
  widths when hidden), because builds before this feature reject a manual layout missing any of them, and treat that as
  auto. Extra keys (`tags`, `attributes`) are ignored by old builds.
- Touch points (from the #804 wiring): `tabs/tab-types.ts`, `tabs/tab-operations.ts` (`createInitialTabState`, persisted
  parse, `buildPersistedPaneTabs`, `newTab`), `tabs/open-folder-in-tab.ts`, `lib/app-status-store.ts` (load parse),
  `pane/persistence-subscriber.svelte.ts` (change key: add `visibleColumns`), `DualPaneExplorer.svelte`
  (`getPaneColumnWidthsKey`, a new `setPaneVisibleColumns`), `pane/initialization.ts`, `FilePane.svelte`,
  `pane/types.ts`.
- MCP: `src-tauri/src/ui_state/pane_state.rs` gains `visible_columns: Vec<String>` beside `manual_column_widths`, filled
  by `pane/mcp/tab-mcp-sync.svelte.ts`, shown in `tools/resources/panes.rs` (Full view only) and in the error report's
  state history (`error_reporter/state_history/mod.rs`).

### Menus and palette

Mirror "Automatic column widths" (#804) everywhere it's wired:

- **Rust menu spec** (`crates/cmdr-menu`): a `FullColumn { Tags, Size, Date, Attributes }` enum (the Rust twin of
  `ToggleableColumn`, serde camelCase) in a new `src/columns.rs`; ids `column_tags`, `column_size`, `column_date`,
  `column_attributes` in `ids.rs`, each mapped both ways to `view.toggleColumnTags` / `…Size` / `…Date` / `…Attributes`;
  a `SubmenuRole::Columns` submenu "Columns" in `bar.rs` placed right before "Automatic column widths";
  `CheckRole::Column(FullColumn)` handled in `spec.rs`, `enabled.rs`, `click.rs`, and `page/bar.rs`.
- **Check state**: `MenuState.visible_columns: AtomicU8` (a bitset; default Size+Date) beside
  `auto_column_widths_checked` in `src-tauri/src/menu/mod.rs`, synced like `sync_auto_column_widths_check`, set by a new
  `update_visible_columns_menu(columns: Vec<FullColumn>)` in `commands/menu_state.rs` (register in `ipc.rs`, add to
  `demo/engine-command-names.ts` and cmdr-demo's `menu.rs`), re-applied on click in `menu_handlers.rs`, read in
  `rebuild.rs` and `page_bar.rs`.
- **TS sync**: rename `pane/column-widths-menu-sync.svelte.ts` to `pane/full-columns-menu-sync.svelte.ts`, owning both
  pushes (`focusedPaneAutoColumnWidths`, a new `focusedPaneVisibleColumns`, null outside Full view or on a snapshot
  path). `focused-pane-availability.svelte.ts` greys the four toggles when it returns null.
- **Header popup**: `context/popups.rs::date_sort_menu` is today the header sort menu plus an optional auto-widths
  check. Rename it `header_sort_menu` and replace the `Option<bool>` with
  `Option<HeaderColumns { auto_widths: bool, visible: FullColumnSet }>`: when `Some` (Full view), it appends a
  separator, the four column checks, a separator, and "Automatic column widths". Picks go out as ONE event
  `full-columns-pick` with payload `FullColumnsPick { pane, pick: AutoWidths | Toggle(FullColumn) }`, replacing
  `auto-column-widths-pick` (`menu/date_sort_menu.rs`, `context/click.rs`, `routes/(main)/listener-setup.ts`). TS:
  `tauri-commands/date-sort-menu.ts` → `header-sort-menu.ts`; `sort-operations.ts::openDateSortMenu` →
  `openHeaderSortMenu`, its dep `getAutoColumnWidths` → `getHeaderColumns`.
- **Palette**: four ids in `command-ids.ts`, entries in `sources/main-window.ts` (nameKey and descriptionKey
  `commands.viewToggleColumnTags.*` and so on), `menu-commands.ts`, handlers in `command-handlers/view-handlers.ts`,
  `explorer-api.ts` (`toggleColumn(column, pane?)`), and `command-dispatch.test-harness.ts`.
- **Toggle chain**: `DualPaneExplorer.toggleColumn(column, pane?)` → `paneRefs[pane].setColumnVisible(column, on)` →
  `FullList.setColumnVisible` → `columns.setVisible` → `onVisibleChange` → `setPaneVisibleColumns` writes the active
  tab's `visibleColumns`.
- **Strings** (`en/menu.json`, `en/commands.json`): `menu.view.columns` "Columns", `menu.view.column.tags` "Tags",
  `….size` "Size", `….date` "Date", `….attributes` "Attributes", and palette labels "Show or hide the Tags column" (and
  so on) with descriptions. Each `@key` says the header reads Modified/Created/Added under "Date".

### Lane A: column model and visibility menus (Opus)

- **Scope**: everything in § "The column model". Not: cells, sorting, the backend.
- **Intentions**: one registry drives order, toggles, fit, and widths, so a future column (or #2132's reordering) is a
  registry entry plus a cell. ❌ No `if (column === 'tags')` ladders outside the registry and the cell switch.
- **Landmines**: the fit's flap guard (measure from settings, never from the fitted layout); manual mode never drops a
  column; `copyColumnWidthsState` must deep-copy so two tabs never share a `$state` proxy (same for `visibleColumns`:
  copy the Set); the header stays a sibling above the scroller (`views/CLAUDE.md`); downgrade-safe widths (above).
- **Tests**: unit tests for `parseVisibleColumns` (absent, malformed, unknown ids, empty), the manual-widths parse (old
  four-field files, new files with extra keys, a name-only file), `layoutColumns` with each visibility combo,
  `fitFullListColumns` dropping in `FIT_DROP_ORDER` order, `seedManualWidths` writing ext/size/date for hidden tracks;
  `FullList.column-widths.svelte.test.ts` extended for hide/show; a menu sync test like the auto-widths one; Rust tests
  in `cmdr-menu` for the submenu, the checks, and the popup's column rows; the palette dispatch harness.
- **DONE**: toggling each column from all three places hides and shows it in the focused pane's active tab, persists
  across restart, inherits to a new tab, and greys out in Brief; old `app-status.json` files load unchanged; the
  narrow-pane fit drops in the new order; Tags and Attributes tracks render (empty) when on.
- **As built** (deviations from the shape above, each for a reason):
  - `ToggleableColumn` is `FullColumn` from `bindings.ts` (generated from `cmdr_menu::columns::FullColumn`), so the
    menus and the registry can't drift. `FullColumnSet` crosses IPC as the same array (`serializeVisibleColumns`'s
    order).
  - `full-list-columns.svelte.ts` owns the whole "what shows" answer: `present` = `wantedColumns` (visible ∩ data-has, a
    pure helper in `full-list-column-fit.ts`) narrowed by `fitFullListColumns` in auto. `FullList` only reads
    `columns.present`; `FullListHeader` takes `present` instead of three booleans.
  - `sortColumnOf` maps Tags and Attributes to their sorts (lane B). Tags and Attributes measure their header label (not
    0), so a toggled-on track reads before lane E's cells land. Their header cells are plain `.header-label` spans; lane
    E swaps them for `SortableHeader`s.
  - View > Columns is a `SubmenuRole::Plain` submenu: each check is tracked, so hosts reach it by id (like Automatic
    column widths) and no `MenuState` field holds the submenu.
  - The popup command is `show_header_sort_menu` (in-page `menu: 'headerSort'`); `DateSortMenuPick` keeps its name for
    lane B. Column rows pick as `HeaderColumnPick` tagged `{ kind: 'autoWidths' } | { kind: 'toggle', column }`, ids
    `header_column_{column}_{pane}` and `auto_column_widths_{pane}`.
  - `TabInfo.visible_columns` is a typed `FullColumnSet`, shown in `cmdr://state` as `[columns: …]` only off the default
    (a tab line doesn't know its own view mode, and a default tab costs no tokens). The error report's pane snapshot
    carries the active tab's set.
  - A row's accessible name keeps its size and date phrases whether those tracks are hidden or fitted out.

## Backend: new sorts, the sweep, and the hold (lane B owns it)

### Sort columns

- `crates/cmdr-sort/src/lib.rs`: add `Tags` and `Attributes` to `SortColumn`; wire words `"tags"`, `"attributes"`
  (extend `the_wire_words_are_the_frontends`).
- `crates/cmdr-listing/src/sorting.rs`:
  - `SortableEntry` gains `tags(&self) -> &[TagRef]` and `listed_flags(&self) -> Option<ListedFlags>` (C's type) plus
    `permissions(&self) -> u32`; `Keyed` precomputes `tag_keys: Vec<NameKey>` (one collation key per tag name, built
    once per row like the name key) only when the sort is Tags.
  - `compare_by_column` arms:
    - **Tags**: compare the tag-name key sequences element by element in the file's own tag order (Finder's), shorter
      prefix first; **untagged rows last in both directions** (the direction flips the tagged block only); ties fall to
      the existing name tie-break.
    - **Attributes**: key = (`has_attributes`, `flag_rank`, `permissions & 0o7777`). Rows with no attribute facts
      (`permissions == 0` and no flags: MTP, WebDAV) last in both directions. `flag_rank` weighs the flags by how much
      they matter: user flags Locked 8, Append-only 4, Hidden 2, No-dump 1; DOS Read-only 8, System 4, Hidden 2, Archive
      1 (Archive is on nearly every SMB file, so it weighs least). Then the mode as a number, which groups identical
      `rw-r--r--` strings together and orders owner bits before group and other. Default order **descending**, so the
      first click puts locked, hidden, and read-only items on top; ascending gives plain files first. **Why**: the
      column's cells are mostly identical modes, so a text sort would be noise; the useful question is "which items are
      special", and grouping by flags then mode answers it while keeping equal cells adjacent.
  - `sort_key_changed` arms: Tags compares tag-name lists; Attributes compares the key triple.
  - `EffectiveSort::resolve`: Tags falls back to Name where the volume can't read tags (no `colorTags` capability),
    following how Created/Added fall back.
- TS: `lib/file-explorer/types.ts` (`SortColumn`, `defaultSortOrders`: tags ascending, attributes descending),
  `lib/commands/types.ts`, `app-status-store.ts::parseSortColumn`, `explorer-api.ts` literal unions,
  `routes/(main)/mcp-listeners.ts`, `routes/(main)/menu-sort-command.ts`.
- Surfaces: `crates/cmdr-menu/src/sort.rs` (word, menu id, check), `bar.rs` Sort by rows "Tags" and "Attributes" after
  "Added", `click.rs`; the header sort menu (`header_sort_menu`, after A's rename; until A merges, `date_sort_menu`)
  gains a separator and "Tags" and "Attributes" rows after the three dates, for Full AND Brief; palette `sort.byTags`
  and `sort.byAttributes` (`command-ids.ts`, `sources/main-window.ts`, `lib/commands/sort-commands.ts`,
  `command-handlers/sort-handlers.ts`); the MCP `sort` tool (`src-tauri/src/tools/schemas/view.rs` enum,
  `tools/actions/view.rs` validation, and its description). The Tags sort row greys out where the volume lacks
  `colorTags`, like Created/Added where a date isn't supported.
- Out of scope: `crates/cmdr-agent-tools`' own `SortBy` (a window-less listing has no tag sweep); say so in its doc.

### Tag changes re-sort their row

`apply_tags_to_listing` (`mutate.rs`) today mutates in place and never re-sorts. Route each changed row through
`update_entry_sorted` (as packages do) and let `sort_key_changed` decide: under a Tags sort it re-places the row; under
any other sort it's false, so nothing moves and the coalesced `modify` diff stays as today. Bulk application during a
sweep under a non-Tags sort must stay a cheap in-place write (no per-row binary search when the key can't change).

### The backend sweep

Replace `pane/file-operations/tag-sweep.ts` (and its call in `listing-loader.ts::handleListingComplete`) with a Rust
task per listing.

- **Wants**: a new command `set_listing_wants(listing_id, wants: ListingWants)` with `ListingWants { tags: bool }` (a
  struct, so later deferred facts join it), stored on the listing. `listDirectoryStart` takes an initial `wants` too, so
  a fresh listing doesn't wait for a second IPC. The frontend recomputes `wantsTags` (loud rule) per pane and pushes
  changes. Lane B wires today's predicate (`listing.showTags` or sort Tags); lane E adds the Tags column.
- **The task**: `crates/cmdr-listing/src/fact_sweep.rs`. On `wants.tags` turning true for a complete listing whose tags
  aren't settled, spawn one sweep: snapshot the listing's paths in chunks of 500 under the cache lock (release between
  chunks), read each chunk through a new host seam, apply through `apply_row_facts(RowFacts::Tags)`, repeat. Cancelled
  by the listing's own cancellation (listing closed, replaced, or navigated away), and when `wants.tags` turns false. On
  finishing, the listing's `tags: TagsState` goes `Settled`.
  - `TagsState = NotWanted | Sweeping { done, total } | Settled` on the cached listing. New rows from the watcher get
    their tags through the existing `tags_io::refresh_rows` path (gated by `wants.tags`), so `Settled` stays true.
  - It doesn't skip rows the visible-range fast path already read: about 50 double reads per folder cost nothing, and an
    empty `tags` can't tell "unread" from "untagged" without another per-row bit.
- **The host seam**: `crates/cmdr-listing/src/host/tags.rs`,
  `trait TagReader { fn read_tags(&self, volume_id: &str, paths: Vec<String>) -> Vec<(String, Vec<TagRef>)>; }`,
  implemented in `src-tauri/src/file_system/tags_io.rs` by the existing `read_for_display` under `TAG_READS`. Update
  `host/CLAUDE.md`'s seam list.
- **Keep the visible-range fast path** (`views/file-list-utils.ts::fetchVisibleRange` → `enrichTags`): visible rows
  still get their tags first. Gate it on `wantsTags`.
- **The hold, first load**: in `streaming.rs::read_directory_with_progress`, after `self.prepare(...)` and before
  `sort_rows`, when the effective sort is Tags and the volume reads tags: read every row's tags through the same chunk
  loop (sink: the row vector, by index), checking the cancel token between chunks, emitting
  `progress(ListingPhase::ReadingTags { done, total })`, then sort, insert, and complete with `TagsState::Settled`. One
  chunk loop, two sinks (pre-cache rows, cached listing); ❌ no second copy of the loop.
- **The hold, re-sort**: `resort_listing` with Tags on a listing whose tags aren't `Settled` starts (or joins) the sweep
  at full speed, emits the same `listing-progress` `ReadingTags` phase for that listing, and returns only once
  `Settled`, then sorts. A newer `resort_listing` for the same listing supersedes a waiting one (it returns a typed
  `ResortOutcome::Superseded`, never a string), so Escape or another sort pick never waits for tags.
- `crates/cmdr-fs/src/volume/listing_tally.rs`: `ListingPhase::ReadingTags { done: u64, total: u64 }`. It counts as
  progress for the stall watch, like the other phases (a slow share must not read as stalled).
- **Remove**: `tag-sweep.ts` and its tests; `enrich_tags` stays for the fast path and the watcher.

### Lane B: new sorts, backend sweep, tag re-sort (Sonnet)

- **Scope**: § "Sort columns", § "Tag changes re-sort their row", § "The backend sweep", plus today's `wantsTags`
  frontend wiring. Not: the loading UI (E), the cells (E), SMB speed (D).
- **Order**: (1) Tags sort, comparator, re-sort, surfaces; (2) `ListingWants`, the sweep, the seam, removal of
  `tag-sweep.ts`; (3) the holds; (4) after C merges, the Attributes arm and its surfaces.
- **Landmines**: call `collator()` before taking the cache lock (`cmdr-listing`); every modify path keeps calling
  `carry_forward_deferred` so a re-stat doesn't blank tags; a failed read leaves its path out of the update (never blank
  existing dots); `TAG_READS` is shared with the fast path and the watcher, so the sweep takes one permit per chunk,
  never all four for its whole run; the listing's `effectiveSortBy` in `listing-complete` must report Tags only when the
  hold actually ran (else Name, from the fallback).
- **Tests**: comparator unit tests (untagged last both directions, prefix order, collation with a non-ASCII locale, the
  Attributes key and its no-facts-last rule, DOS vs user flags); `sort_key_changed` for both; an `update_entry_sorted`
  test that a tag change moves a row under Tags and doesn't under Name; a sweep test with a fake `TagReader` (chunks,
  cancellation on close, `wants` off mid-sweep, `Settled` at the end); a streaming test that a Tags-sorted open emits
  `ReadingTags` progress and completes sorted; a resort test for the wait and for `Superseded`; MCP `sort` accepting the
  new words; `parseSortColumn` round trip.
- **DONE**: sort by tags and by attributes work from every surface; no `tag-sweep.ts`; a 200k local folder sweeps with
  no `getFileRange` calls beyond the visible range; tag edits re-sort under Tags only.

## Attributes on `FileEntry` (lane C owns it)

- **The field**: `pub listed_flags: Option<ListedFlags>` on `FileEntry` (`crates/cmdr-fs/src/entry.rs`), serialized with
  `skip_serializing_if = "Option::is_none"`, so rows with no flags cost zero bytes on the wire.
  - `ListedFlags` (new, `crates/cmdr-fs/src/metadata/listed.rs`):
    `enum ListedFlags { User(UserFlags), Dos(DosAttributes) }`, serde as `{ "user": n }` / `{ "dos": n }`; `UserFlags`
    and `DosAttributes` gain `Serialize`/`Deserialize`/`specta::Type` as transparent `u8`s, with the bit layout
    documented on the type (TS decodes by named constants generated next to the bindings, ❌ never magic numbers in
    components).
  - The enum names the scheme, so the frontend knows "DOS letters" from the row itself, and a DOS row with no letters
    set is still `Dos(NONE)`. A local row with no flags is `None`.
  - `permissions`, `owner`, `group` already exist; no change.
- **Where it's filled** (all at no extra I/O):
  - Local, macOS bulk path (`crates/cmdr-local/src/reading/bulk.rs`): `attrs.flags` is already read for `UF_HIDDEN`; map
    the four user bits through one `UserFlags::from_st_flags(u32)` in `metadata/flags.rs` (the one place raw bits live).
  - Local, `read_dir` + `lstat` path (`reading.rs::entry_from_lstat` / `entry_from_metadata`): `MetadataExt::st_flags()`
    on macOS, through the same function; Linux: `None` (no `st_flags`; `chattr` needs an ioctl per file).
  - SMB (`crates/cmdr-smb/src/volume/mapping.rs`): `directory_entry_to_file_entry` and `file_info_to_file_entry` both
    get `Dos(...)` from smb2's `attributes: FileAttributes`, which every listing path (streaming listing, refresh, the
    watcher's re-stat through `get_metadata`) already receives and drops today. Reuse `mapping.rs::user_flags_of`'s bit
    reading for the DOS bits.
  - Other backends: no flags in their listings (verified 2026-12-20 by reading each mapper): SFTP, NFS, ADB, and
    archives set `permissions`; S3 sets a mode only on HEAD; WebDAV and MTP set nothing. They stay `None`.
- **Carry-forward**: a watcher re-stat produces a fresh entry with fresh flags, so no carry-forward is needed (unlike
  tags). Check that `chflags` and an attributes-dialog change emit a modify for the row (they should, via FSEvents).
- **Size budget**: add a `size_of::<FileEntry>()` regression test pinning the new size; the field should fit in existing
  padding or cost at most 8 bytes per row in the cache.

### Lane C: attributes on `FileEntry` (Sonnet)

- **Scope**: the above. Not: wording (E), the comparator (B).
- **Landmines**: `UserFlags` doc says `SF_*` system flags are never in it; keep that. `is_hidden` stays as is (it also
  folds in `/.hidden` and dot names). The SMB mapping must not change `is_hidden`.
- **Tests**: `cmdr-local` reading tests with `chflags uchg` / `hidden` on both the bulk and `read_dir` paths (the parity
  test in `reading_parity_test.rs` covers the pair); SMB mapping unit tests for each DOS bit; an SMB integration test
  against the Docker fixture (`test/smb-servers/`) that a read-only, hidden file lists with `Dos(READ_ONLY | HIDDEN)`;
  the `size_of` pin; the serde shape (`{"user":2}`, absent for `None`).
- **DONE**: bindings carry `listedFlags`; local and SMB rows carry their flags on first listing and after a watcher
  re-stat.

## SMB tag-read speedup (lane D)

### Findings (verified 2026-12-20 by reading `crates/cmdr-smb` and smb2, against

`docs/notes/smb-finder-tags-2026-10-31.md` and smb2's `docs/benchmark-findings.md`)

- Today: `tags_io` → `SmbVolume::read_xattr_many` (`crates/cmdr-smb/src/volume/xattrs.rs`) → smb2
  `Tree::get_xattr_many`, one compound CREATE(stream) + READ + CLOSE per file (already compounded, one round trip),
  pipelined with `buffer_unordered(16)` on the MAIN session.
- The ceiling isn't round trips: the note measured flat throughput for windows 8–128. It's Samba serving one connection
  on one process, about 0.8 ms of server work per file (~1,100 files/s, so 200k ≈ 3 min).
- **What doesn't help**: compounding (already done), deeper pipelining or more credits (measured flat), the verified
  mode's stream listing (a failed open costs about the same as a stream list; at most ~20% in sparse folders, and twice
  as slow when every file is tagged), FileFullEaInformation (still one open per file).
- **What helps most: more connections.** Samba runs one process per connection. smb2 measured 2,054 files/s on two
  connections against 1,359 on one (LAN), and the index scan's pool measured ~3.8× for listings at its `SCAN_POOL_SIZE`
  (`crates/cmdr-smb/src/volume/scan_pool.rs`). Four sessions should bring 200k files to under a minute.
- **A real skip filter, if the server proves it**: QNAP stores tags as the xattr
  `user.com.apple.metadata:_kMDItemUserTags`, so Samba may report `EaSize > 0` in FileIdBothDirectoryInformation for
  exactly the tagged files. smb2 already parses `ea_size` but doesn't expose it on `DirectoryEntry`. Where it holds, a
  5%-tagged folder needs 20× fewer opens. It doesn't hold on `streams_xattr` servers that filter DosStream xattrs out of
  the EA list, so it must be proven per share before it's trusted.
- **Not now: AAPL `READ_DIR_ATTR`** (Samba `vfs_fruit`'s `readdir_attr`) returns each entry's FinderInfo in the
  directory listing, so label COLORS come free, but not tag names or colorless tags, and it's a connection-wide switch
  that can zero file ids (`fruit:zero_file_id`, which breaks `node_id`). Worth a separate issue only if a colors-only
  path is ever wanted.

### Lane D: SMB sweep over extra sessions (Sonnet; may change smb2)

- **Scope**:
  1. A bulk-read session pool for xattr reads: generalize `scan_pool.rs` so `read_xattr_many` with more than one chunk
     spreads chunks round-robin over up to `TAG_POOL_SIZE = 4` extra sessions (opened lazily on the first big sweep,
     closed after an idle timeout, reconnect and fallback to the main session exactly like the scan pool's failure
     handling). The pane's main session keeps serving browsing. The pool size respects the scan pool's global budget, so
     an index scan and a sweep together don't open eight logins.
  2. smb2: expose `ea_size` on `DirectoryEntry` (`crates/smb2/src/client/tree.rs`), carried into cmdr-smb's listing as a
     backend-internal hint (`#[serde(skip)]`, like `node_id`).
  3. An experiment, behind a per-share calibration: during a share's first sweep, read every file AND record `ea_size`;
     if every tagged file had `ea_size > 0`, later sweeps on that session skip files with `ea_size == 0`. Any tagged
     file seen with `ea_size == 0` disables the filter for the session. Ship it only if the QNAP and the Docker Samba
     fixture both calibrate as expected; otherwise drop step 3 and record why in `crates/cmdr-smb/DETAILS.md`.
- **Landmines**: logins cost; never open the pool for a visible-range read (one chunk). A DFS-linked path keeps today's
  one-at-a-time retry. Pool sessions must use the same credential the main session holds (no new prompts). `TAG_READS`
  permits: one per chunk, so the pool's concurrency comes from chunks in flight, capped at the pool size.
- **Tests**: `crates/cmdr-smb/examples/tag_sweep_bench.rs` extended with a pool size flag; integration tests against the
  Docker fixture for round-robin, a member dying mid-sweep, and fallback; smb2 unit test for `ea_size` on entries.
- **Measure**: the bench on the QNAP over Tailscale and LAN at pool sizes 1, 2, and 4, 2,000 files (5% tagged) and
  20,000 files; record results in a new `docs/notes/smb-finder-tags-<date>.md` linked from `tags_io`'s DETAILS section.
  Target: ≥3,000 files/s at four sessions on LAN.
- **DONE**: a 200k-row SMB folder sorted by tags settles in under a minute on the QNAP LAN (or the note says why not and
  what the measured number is).

## Frontend cells, headers, and the loading sub-state (lane E owns it)

- **Tags cell**: `views/tags-cell.ts` (new): `tagsCellParts(tags: TagRef[]): TagCellPart[]` (dot color or none, name),
  the single source for the cell (`TagsCell.svelte` in `selection/` beside `TagDots.svelte`) and the measurer. Parts
  separated by the dot-gap token; overflow truncates with an ellipsis; the cell's tooltip and accessible name list every
  tag ("Red, Work"). Reuse `tag-dots-utils.ts` for dot sizes and colors.
- **Name dots rule**: `FullList.svelte`'s `showTags` becomes `showTags && !present.has('tags')`; the same flag feeds
  `measureFullListNameWidth`. Brief keeps today's rule.
- **Attributes cell**: `views/attributes-cell.ts`:
  `attributesCellText(permissions, listedFlags): { mode: string; letters: string; tooltip: string }`. Mode: the nine
  `rwx` characters with `s`/`S`/`t`/`T` for setuid, setgid, sticky, shown when `permissions != 0` (the `FileEntry` doc:
  0 means no permission concept). Letters, in a fixed order after a space: user flags Locked `L`, Hidden `H`,
  Append-only `A`, No-dump `D`; DOS Read-only `R`, Hidden `H`, System `S`, Archive `A`. Each letter is its own catalog
  key with an `@key` asking translators to keep it one character; the tooltip spells them out, reusing the attributes
  dialog's flag names where keys exist. Monospace-like alignment through the `tabularize` path if the font needs it.
- **Measuring**: `computeFullListColumnWidths` measures both cells over the visible rows through those functions, plus
  their header labels with `HEADER_*` chrome; `computeFullListMinWidths` gets real minimums.
- **Sortable headers**: `FullListHeader.svelte` gets `SortableHeader column="tags"` and `column="attributes"` when those
  tracks show. Brief's header row (`BriefList.svelte`) adds "Tags" and "Attributes" `SortableHeader`s after "Added",
  following how it lays out its six today; the shared header sort menu already offers both (lane B).
- **`wantsTags`**: one function,
  `pane/tags-wanted.ts::paneWantsTags({ colorTags, viewMode, tagsColumnShown, showTagsSetting, sortBy })`, pushed
  through `set_listing_wants` whenever an input changes; it also gates the fast path.
- **Loading metadata sub-state**:
  - First load: `ui/LoadingIcon.svelte` gets a `readingTags` branch ABOVE the finalizing branch (today finalizing wins,
    and `ReadingTags` arrives after `listing-read-complete`): "Loading metadata…" (working copy, `@key` says David
    reviews it), "1,234 of 200,000" with `formatInteger`, a `ProgressBar`, and an ETA ("About 2 min left") from a rate
    smoothed like `file-operations/scan-throughput.ts` (`ScanThroughput`) and worded through `#lib/units`'
    `formatDuration`. No ETA in the first two seconds or under 1% done (honest ETA).
  - Re-sort: `pane/sorting/sort-operations.ts` picking Tags on an unsettled listing puts the pane into a `sortHold`
    state that shows the same loading cover over the retained rows, fed by `listing-progress` for that listing id.
    Escape (and any other sort pick) re-sorts by the previous column, which supersedes the waiting call; the requested
    sort reverts in menus and header.
- **Tests**: `tagsCellParts` and `attributesCellText` unit tests (colorless tags, many tags, mode edge cases with
  setuid/sticky, DOS-only rows, no-facts rows); a renderer-vs-measurer parity test for both cells (the pattern the other
  cells use); `FullList` tests that Name loses its dots exactly when the Tags column shows; `FullListHeader.test.ts` for
  the two sortable headers; `BriefList.sort-menu.test.ts` and header tests for the new sorts; `LoadingIcon` test for the
  branch order and ETA gating; a sort-operations test for the hold and its Escape.
- **DONE**: both cells render and measure from one function each; a Tags-sorted pane opens only once settled, showing
  progress and ETA; a re-sort to Tags holds, then shows settled rows; Escape cancels the hold.

### Lane E (Sonnet, after A, B, C)

- **Scope**: § "Frontend cells, headers, and the loading sub-state". Not: menus (A), backend (B).
- **Landmines**: `displayedDateColumn` rules stay (Full shows ONE date of `rowsSort`); nothing visible in Brief may wait
  on the width IPC; retained rows stay paint-only during the hold; the loading cover's grace delay
  (`listing-presentation.svelte.ts`) applies to the hold too, so a fast settle never flashes it.

## Lane F: docs, E2E, perf, translations (after D and E)

- **Docs**: `views/CLAUDE.md` + `DETAILS.md` (column registry, visibility, fit order, the two cells in the
  renderer/measurer contract), `pane/` docs (the hold), `crates/cmdr-listing/DETAILS.md` § "Finder tags" (backend sweep,
  `TagsState`, tags now re-sort under Tags), `file_system/DETAILS.md` § "Finder tags" (the seam, no FE sweep),
  `crates/cmdr-sort` and `crates/cmdr-fs` docs (`ListedFlags`), `crates/cmdr-smb/DETAILS.md` (the pool),
  `docs/architecture.md` pointers if a subsystem line changes. Then wipe this spec per `docs/specs/DETAILS.md` § "Wiping
  a shipped spec".
- **E2E** (Playwright, `test/e2e-playwright/CLAUDE.md`): toggle each column from the header menu and see it
  appear/disappear and survive a restart; sort by tags in a folder with tagged files (a seeded fixture) and assert order
  with untagged last; sort by attributes with a locked file on top; Brief header offers both sorts.
- **Perf** (`docs/notes/performance/README.md` first): a 200k-file local folder (generated once under the test data
  dir):
  1. `listing-complete` time with Tags column off and Name dots off, before (main) and after: must be within noise.
  2. Same with the Tags column on: first paint unchanged (the sweep runs after complete), sweep duration recorded.
  3. Sort by tags: time to settled, local and on the QNAP share.
  4. `getFileRange` payload bytes for 100 rows before and after (the `listedFlags` cost).
  5. A `cmdr-listing` bench sorting 200k synthetic entries by Name, Tags, and Attributes. Record in
     `docs/notes/performance/file-list-columns-<date>.md`.
- **Translator pass**: per `docs/guides/i18n-translation.md`, for every new key.

## Invariants (the conformance review checks these)

1. No tag I/O when `paneWantsTags` is false, on any path (sweep, fast path, watcher refresh).
2. First paint with Tags column and tag sort off is unchanged within noise (perf item 1).
3. Renderer and measurer share `tagsCellParts` and `attributesCellText`.
4. Old `app-status.json` tabs load with Size and Date visible and their widths intact; a file written by the new build
   loads its widths in a build from before this feature.
5. Hiding the sort column keeps the sort.
6. Untagged rows sort last in both directions; rows with no attribute facts sort last in both directions.
7. A Tags-sorted pane never shows unsettled rows; a tag change re-sorts only under Tags.
8. One chunk loop for tag reads (hold and sweep), one `ListingPhase::ReadingTags`, typed supersede, no string matching.
9. The SMB pool never opens for a one-chunk read and never prompts for credentials.
