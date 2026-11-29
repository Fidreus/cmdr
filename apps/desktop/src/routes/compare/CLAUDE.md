# Compare window

"Compare by content" (⇧F3) in its own `compare-*` window: an aligned, color-marked text diff, or a byte compare for
binaries. The diff is computed in Rust (`crates/cmdr-viewer/DETAILS.md` § "Compare by content"); this route only draws
what `compare_*` answers. The opener and the which-two-files rule are `lib/file-compare/`.

## Module map

`+page.svelte` is the window shell (open, progress, failure, close). `CompareTextPane` owns the view state and hands
rows to `CompareTextView` (virtual scroll) and `CompareRow`; `CompareBinaryPane` wraps two `RawByteView`s. Inventory and
flows: `DETAILS.md`.

## Must-knows

- **Every coordinate is a display ROW**, not a line: fillers, folds, and long-line continuations are rows too. Line
  numbers ride on the cells. ❌ Never infer one from a row index. (§ "Rows")
- **One vertical scroller holds both sides**, so they can't drift. ❌ Don't add a second scroller plus a sync. Each
  column scrolls sideways on its own, through CSS variables on the sticky layer. (§ "Virtual scrolling")
- **A short `compare_get_rows` answer is normal**: walk on from what the chunk says, and stop on an empty one
  (`compare-rows.svelte.ts`). (§ "Virtual scrolling")
- **Inline ranges are UTF-16 units** and go through the viewer's `segmentLine`, ❌ never sliced by hand.
- **Never color alone**: every changed row carries a `−` / `+` / `~` mark and screen-reader words (WCAG 1.4.1). The
  `--color-diff-*` tokens are opaque on purpose: `docs/design-system.md` § "Text diff colors".
- **An ignore switch drops `expandedFolds`**: a fold's id is its first hidden left line, which a re-diff can move. "Show
  all lines" keeps them.
- **`compareFindChange` answers strictly after or before `fromRow`**; the change cursor relies on it, and jumps run one
  at a time so the count can't drift. (§ "Change navigation")
- **Rust installs only the newest view change**, so every `compareSetView` success is the session's layout: apply it
  unless a later one was, and on failure restore `appliedView`. (§ "View changes")
- **Keys are registry commands** in the `Compare window` scope (`compare-keyboard.ts`), ❌ never raw key matching.
- **Each pane's top bar IS the title bar** (`data-tauri-drag-region`, `--titlebar-height` from `+layout.svelte`, a 72 px
  gutter for the window buttons under an overlay title bar); until a pane mounts, the shell's strip stands in.
- **Close the session on teardown** (`compareClose` in `onDestroy`); the backend also closes it on `Destroyed` for
  `compare-*` labels (`app_lifecycle.rs`).
