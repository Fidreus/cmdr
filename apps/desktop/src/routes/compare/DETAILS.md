# Compare window: details

Must-knows are in `CLAUDE.md`. The backend (reading, diffing, segments, folds, caps) is `crates/cmdr-viewer/DETAILS.md`
§ "Compare by content", and the commands are `apps/desktop/src-tauri/src/commands/DETAILS.md`.

## Module map

- `lib/file-compare/compare-inputs.ts`: the pure which-two-files rule. `lib/file-explorer/pane/compare-by-content.ts`
  reads the panes and toasts a refusal; `lib/file-compare/open-compare.ts` opens a `compare-<n>` window.
- `+layout.svelte`, `+page.svelte`: the window shell. It reads the URL, calls `compareOpen` with its window label, shows
  `CompareOpenProgress` only once an open has run 400 ms, turns a typed `CompareError` into copy
  (`compare-open-failure.ts`), and closes the session on teardown. Past the text cap it offers "Compare bytes instead".
- `CompareTextPane.svelte`: owns the `CompareView`, the layout and its version, the layout choice, and the change
  cursor. Renders `CompareToolbar` and one of the two layouts, plus the `LiveAnnouncer`.
- `CompareToolbar.svelte`: ↑ / ↓ change buttons (tooltips name the live keys), "N differences" and "Change 2 of 7", and
  the gear's house `Menu` of toggles (the three diff options, "Align changes").
- `compare-data.svelte.ts`: what both layouts share, so a switch refetches nothing: a line store per side
  (`compare-lines.svelte.ts`, 100-row blocks, generation-guarded; an answer for a block evicted while in flight is
  dropped, so no row is cached that nothing will evict) and the segment store (`compare-segments.svelte.ts`, 1,000-row
  blocks per axis merged into one list in file order, keyed by where a segment starts on both sides).
- `CompareConnectedView.svelte`, `CompareAlignedView.svelte`: the two layouts (below). Both draw rows with
  `CompareLineCell.svelte` (one side's cell: text, number toward the middle, tint, inline marks, fold, ending tag)
  inside `CompareScroller.svelte` (the virtualised scroller), with `CompareScrollbar.svelte` (thumb plus change ticks),
  `CompareHbar.svelte` (a text column's horizontal scrollbar), and `CompareFileHeaders.svelte`.
  `compare-line-measures.svelte.ts` grows each side's number width and widest line.
- `compare-view-api.ts`: what the pane calls on either layout (`navAxis`, `topRow`, `scrollToChange`, `readingRow`,
  `showReadingRow`).
- Pure: `compare-sync.ts` (axis mapping, the follow rule), `compare-ribbons.ts` (ribbon paths), `compare-aligned.ts`
  (aligned row → side rows), `compare-navigation.ts` (a target's row per axis, the lines it spans),
  `compare-reading-line.ts` (the line at the top, found again after a re-layout), `compare-text.ts` (row height, ruler
  ticks, column measuring, encoding labels).
- `compare-layout-pref.ts`: reads and writes "Align changes" (`compare.alignChanges`).
- `CompareBinaryPane.svelte`: the verdict banner and two `RawByteView`s (`routes/viewer/DETAILS.md` § Raw byte view),
  scroll-synced by byte offset, opened at the first difference, differing bytes tinted and underlined.

## Segments

Each side is its own list of display rows (a long line splits into continuation rows, a folded equal stretch is one fold
row), and no row is ever a filler. Segments partition both sides AND the aligned axis, in file order: `equal`, `fold`
(one row each side), `inserted` (left range empty: its start is the insertion point), `deleted`, and `modified`. Each
takes `max(left, right)` aligned rows (a fold one). Change blocks carry their 1-based number.

`mapRow` maps a row (fractional) between axes through the segment holding it: left ↔ right linearly (1:1 across an equal
stretch, proportionally through a block), side ↔ aligned by offset, since a side's rows sit at the top of its aligned
block and its fillers after them. A row at an insertion point belongs to the segment after the empty range. Outside the
known segments the offset from the nearest edge carries over; `canMap` says when the answer is exact.

Rust answers a `modified` line with empty `inline` exactly when it differs from its partner in nothing but its ending;
the cell then shows the ending as a tag (`differsOnlyByEol`).

## Connected layout

Each side is a `CompareScroller` over its own rows. Left rows mirror (`row-reverse`) so both number columns meet at the
middle strip, and both texts start at their outer edges. Where a side lacks a block, a 1 px line in the block's hue
crosses that side at the insertion point. The strip holds one SVG (`CompareConnector`) of ribbons
(`compare-ribbons.ts`): per change block on screen, a shape from its left rows to its right rows whose long edges are
cubic béziers with flat ends, filled with the block's tint and edged 1 px in its border hue; an empty side narrows to
its insertion line. They're recomputed from both positions on every scroll, over the cached segments.

### Scroll sync

The side the person scrolled last (wheel, keys, scrollbar, tick) leads. Its top row maps through the segments onto the
follower (`followerTop`), so top rows line up and a jump's block starts line up on both sides. Two corrections, one per
end. At the start, a block the leader lacks at row 0 (the follower's file opens with lines the leader's doesn't have, or
the leader is empty) would map the follower past it, hiding it above the top: the leader at its top pins the follower to
its top, and over the leader's first screenful the follower catches up by that head start. At the end, when the files
end differently, the leader's last position maps short of the follower's end, so over the leader's last screenful the
follower runs ahead by that shortfall and reaches its own end with the leader's. On a leader under two screens long the
two overlap and add up. Decision: a plain top-row map with edge corrections, not an anchor running through the viewport,
because the latter misaligns block starts on any file under a few screens long.

`CompareScroller.setTop` is the only programmatic move, and it reports `user: false`; its scroll event (the echo) is
ignored. So is the browser's own clamp when a re-layout shortens the spacer under the position: the scroller takes it as
its move (`user: false`), so a shorter layout never hands the lead to the side that clamped. Only `user: true` sets the
leader and moves the follower, so the two can't chase each other. When the segment under the leader isn't cached, the
follow waits once for it; new segments re-run the follow too.

## Aligned layout

One `CompareScroller` over aligned rows. `alignedRowAt` says which side row each draws, or a filler (the block's tint at
30% with a faint hatch, `aria-hidden`). The middle strip carries the block's tint across. Both scrollbars drive the one
scroller, and both carry the aligned rows' ruler (`layout.rulerAligned`), so each tick sits at its block.

Switching layout keeps the reading position: the old layout's top row maps to a left row (`readingRow`), and the new one
opens there (`startRow`).

## Scrolling details

Each scroller follows the raw byte view's recipe (spacer, sticky layer, `translateY` remainder); past
`MAX_RAW_SCROLL_HEIGHT` it runs `scaled` and steps whole rows. Its native vertical scrollbar is hidden in favor of
`CompareScrollbar`, whose track carries the change ticks (`layout.rulerLeft` / `rulerRight`, or `rulerAligned` in the
aligned layout); a press jumps there and drags on. Each text column scrolls sideways on its own through a `CompareHbar`
under its text, clear of its numbers; offsets reach the cells as `--spacing-compare-scroll-left-left` / `-right`. Widths
count columns (`textColumns`: tabs to the next stop of 4, wide characters two) and only grow until the next layout.

## Change navigation

⌥↓ / ⌥↑ (and the toolbar arrows) ask `compareFindChange` on the layout's axis (`left` connected, `aligned` aligned) for
the first block starting strictly after or before a row: the last target's, or, after a hand scroll, the top row
(forward asks from the row above, so a block starting AT the top counts; at row 0 the cached segments answer). The
target names its number, so "Change 2 of 7" is always true; a hand scroll hides it. The view puts the block a quarter
down (`changeLead`). Jumps run one at a time (a press meanwhile is queued, the latest kept), and a re-layout mid-jump
drops the answer. Each is announced with the lines it spans: the left side's, or the right side's for an insert-only
block.

## View changes

A toggle or a fold expansion sends the whole `CompareView` to `compare_set_view`, numbered in send order. Rust installs
only the newest change that started, so every success is what the session holds: the pane applies it unless a later
answer already was (`appliedRequest`). When the newest change fails, the options go back to `appliedView`, the view of
the layout on screen, ❌ never the view before the click. A new layout drops every cached line and segment.

A fold on screen belongs to `appliedView`'s diff, so a fold click while an ignore change is still re-diffing (`view` and
`appliedView` differ in an `ignore_*` option) is dropped: its id may name another fold, or none, in the diff that lands.
"Show all lines" or another expansion in flight keeps the diff, so a click then still counts. An applied expansion gives
focus back to the view, since the re-layout unmounted the fold's button and left focus on the body; the change keys are
also heard from the body (the pane's window keydown), so they never go dead.

A re-layout renumbers the rows, so the views would keep a top row index that now shows other text. The pane keeps the
reading position by LINE: as the answer lands it reads the left line at the top from the still-cached rows (a
continuation walks back to its line, a fold names its first hidden line), and once the new layout is up it finds the row
showing that line (`findRowOfLine`: probes `compare_get_lines` near the old index, galloping out then bisecting, at most
64 probes) and scrolls there (`showReadingRow`), keeping the offset into a long line. Until then, or when the line isn't
found, the old index stays, clamped. A hand scroll or a newer layout meanwhile wins.

## Decision: a separate window, not a viewer mode

The viewer page is built around one session, so a second session would touch most of it. A separate route keeps both
simple. The panes take only a `CompareOpenResult` and assume nothing about their window, so a viewer-hosted diff could
mount them later.
