# Reorder drag

The one drag-to-reorder system for a horizontal row of items: tabs in a tab bar
(`../tabs/tab-drag-controller.svelte.ts`) and Full view's column headers
(`../views/full-list-column-reorder.svelte.ts`). A controller per use decides what a position means; this owns the
gesture, the slot math, and the visuals.

## Module map

- `pointer-drag-session.ts`: press, threshold, moves, then one `drop` or `end`. Esc, blur, and `pointercancel` cancel.
- `drop-slot.ts`: pure slot arithmetic (`dropSlotAt`, `slotLineX`, `resolveDrop`).
- `ReorderDragOverlay.svelte` + `reorder-drag-view.ts`: the see-through ghost, the 2px accent line, the cursor layer.

## Must-knows

- **Pointer events on `window`, ❌ never HTML5 drag and drop**: Tauri's native file-drop handler owns that channel.
- **A drop swallows the `click` that follows**, or it would also click what was grabbed (switch tabs, sort a column). ❌
  Don't drop the stale-release disarm (a buttonless `pointermove`, a fresh `pointerdown`): it'd eat the next real click.
- **Mount the overlay outside any `transform`ed ancestor**: it's `position: fixed`, and a transform (Full view's header
  in manual widths) would make it fixed to that box instead.
- A second drag system is the smell this module exists to stop: reuse it.

Why each piece is shaped the way it is: `DETAILS.md`.
