# Compare window: details

Must-knows are in `CLAUDE.md`. The backend (reading, diffing, layout, folds, caps) is `crates/cmdr-viewer/DETAILS.md` §
"Compare by content", and the commands are `apps/desktop/src-tauri/src/commands/DETAILS.md`.

## Module map

- `lib/file-compare/compare-inputs.ts`: the pure which-two-files rule (two selected files in the focused pane, else the
  cursor file in each pane, left first) and its typed refusals. `lib/file-explorer/pane/compare-by-content.ts` reads the
  panes and toasts a refusal.
- `lib/file-compare/open-compare.ts`: builds `/compare?left=…&leftVolume=…&right=…&rightVolume=…` and opens a
  `compare-<n>` window cascaded from the main one.
- `+layout.svelte`, `+page.svelte`: the window shell. It reads the URL, calls `compareOpen` with its window label, shows
  `CompareOpenProgress` only once an open has run 400 ms, turns a typed `CompareError` into copy
  (`compare-open-failure.ts`, which reuses the viewer's `viewerErrorCopy` per side), and closes the session on teardown.
  Past the text cap it offers "Compare bytes instead", which reopens with `mode: 'bytes'`.
- `CompareTextPane.svelte`: owns the `CompareView` (switches, `expandedFolds`), the layout and its version, and the
  change cursor. It renders `CompareToolbar`, `CompareTextView`, `CompareOverviewRuler`, and `CompareStatusBar`.
- `CompareTextView.svelte`: the virtualised two-column view. `compare-text-view-api.ts` is its imperative surface
  (`scrollToRow`, focus).
- `CompareRow.svelte`: one display row: gutter mark, line number, inline-marked text, filler hatch, fold button, and a
  line-ending tag when that is the only difference.
- `compare-rows.svelte.ts`: the block cache (100 rows a block, 12 kept beyond the window), cleared on every layout. A
  block enters its loading set only under the current layout generation (`startBlock`), and `ensure` stops at a
  re-layout, so a stale walk can't leave a block marked loading with nothing coming to fill it.
- `compare-text.ts`: pure helpers (row height, change spans, widest line in columns, the screen-reader words).
- `compare-keyboard.ts`: maps a keydown to `nextChange` / `prevChange` through the registry.
- `CompareBinaryPane.svelte`: the verdict banner and two `RawByteView`s (`routes/viewer/DETAILS.md` § Raw byte view),
  scroll-synced by byte offset, opened at the first difference, with differing bytes tinted and underlined.

## Rows

The backend lays out display rows: `Equal`, `Added` (filler on the left), `Removed` (filler on the right), `Changed`
(both sides, with inline ranges), and `Fold` (a run of unchanged lines with its `hiddenLines`). A line longer than
20,000 UTF-16 units splits into continuation rows (`continues: true`), aligned on both sides. `layout.ruler` is a
512-bucket summary for the overview ruler, so the ruler never needs the rows.

Empty `inline` on a `Changed` row means the texts are equal and only the line ending differs; the row then shows the
`eol` tag. An `Equal` row never does, even when its endings differ (under "ignore line endings" they're equal by
choice). A pair sharing under 30% of its text gets one range over each whole line.

## Virtual scrolling

The recipe is the raw byte view's: a spacer sized to `totalRows × rowHeight` (capped at `MAX_RAW_SCROLL_HEIGHT`) gives
the scrollbar its range, and a sticky, viewport-sized layer holds only the visible rows plus a four-row margin, offset
by `translateY` for the sub-row remainder. Past the cap, one scrollbar pixel spans many rows, so the view runs `scaled`:
`topRow` is the position, and the wheel and keys step whole rows (`../viewer/raw-byte-view.ts` helpers, given this
view's row height). The view ignores the echo of its own `scrollTop` writes (`ownScrollTop`).

Horizontal scroll is per column: two scrollbar strips sit at the bottom of the sticky layer, and their offsets land on
the layer as `--spacing-compare-scroll-left-left` / `--spacing-compare-scroll-left-right`, which the cells translate by.
The strips' width follows the widest line seen since the last layout, which only grows, so the scrollbar doesn't jitter.
It counts COLUMNS (`textColumns`): a tab runs to the next stop of `COMPARE_TAB_SIZE` (4, the app's `tab-size`, which the
cells set explicitly to match), and an East Asian wide or fullwidth character takes two. It runs on fetched rows only,
with a fast path below U+1100.

## Change navigation

⌥↓ / ⌥↑ (and the toolbar arrows) ask `compareFindChange(sessionId, fromRow, forward)` for the first change row strictly
after or before `fromRow`. A mixed block (removed lines next to added ones) is one change. The pane keeps a cursor
(`cursorChange`, `cursorRow`): after a jump it knows "Change 2 of 7"; a hand scroll, a ruler click, or a re-layout makes
it unknown (`null`), and the next jump starts from the top visible row. A forward jump without a cursor asks from
`topRow - 1` (or checks row 0 at the very top), so a change starting AT the top row is the one it lands on.

Jumps run one at a time: a press while one is in flight is queued (only the latest), and runs from where the first
landed, so key repeat can't land twice on one change and count it twice. Each jump is announced through `LiveAnnouncer`
with the lines it spans, walking at most five fetches to find a long change's end; an announcement a newer jump overtook
stays quiet. The lines named are the left side's, or the right side's for a block that only adds: the two sides' numbers
drift apart, so a range across both would mean nothing.

## View changes

A toggle or a fold expansion sends the whole `CompareView` to `compare_set_view`, numbered in send order. Rust installs
only the newest change that started (`crates/cmdr-viewer/DETAILS.md` § "Compare by content"), so every success is what
the session now holds: the pane applies it unless a later answer already was (`appliedRequest`). When the newest change
fails, the switches go back to `appliedView`, the view of the layout on screen, ❌ never the view before the click,
which may never have been laid out.

## Decision: a separate window, not a viewer mode

The viewer page is built around one session, so a second session would touch most of it. A separate route keeps both
simple. The panes take only a `CompareOpenResult` and assume nothing about their window, so a viewer-hosted diff could
mount them later.
