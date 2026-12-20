# Reorder drag details

## Who uses it

- Tabs: `../tabs/tab-drag-controller.svelte.ts` (one controller over both bars, cross-pane moves), its rules in
  `../tabs/DETAILS.md` § Moving a tab.
- Full view column headers: `../views/full-list-column-reorder.svelte.ts`, its rules in `../views/DETAILS.md` §
  Reordering columns.

Each controller builds a `ReorderDragView` for the overlay and resolves the drop itself. Neither re-implements the
gesture.

## The gesture (`pointer-drag-session.ts`)

- **Decision**: pointer events on `window`. **Why**: HTML5 drag and drop belongs to Tauri's native file-drop handler
  (`../drag/drag-drop-controller.svelte.ts`, which is for FILE drags and holds no reorder logic).
- `begin` takes a primary-button press only. It becomes a drag after `DRAG_THRESHOLD_PX` (5 px) of travel; below that
  it's a plain click, and the session ends with `end` so the click goes through.
- Every move after the threshold calls `move(x, y)`; the release calls `drop(x, y)` exactly once. Esc (heard in the
  capture phase and claimed, so nothing else also acts on it), the window losing focus, `pointercancel`, and a newer
  `begin` all end it with `end` instead.
- **Gotcha**: a drop must swallow the `click` that follows the release, or it would also act on what was grabbed. One
  capture-phase listener eats it, and a zero-delay timer takes the listener down when no click comes. The same goes for
  a drag cancelled with the button still down (Esc): the release that follows is still owed.
- **Gotcha**: a release the window never saw (the user switched apps mid-drag and let go there) would leave that wait
  armed and eat the next real click. Two things disarm it: a `pointermove` with no button down, and any fresh
  `pointerdown`.
- Pinned by `../tabs/tab-drag-controller.svelte.test.ts` (the full lifecycle through the tab controller) and
  `../views/full-list-column-reorder.svelte.test.ts`.

## Slots (`drop-slot.ts`)

A row with `n` items has `n + 1` slots. `dropSlotAt` picks one from the pointer (an item's left half lands before it,
its right half after it, everything past the last middle appends), `slotLineX` places the line (the middle of a gap, an
outer edge at either end), and `resolveDrop` turns the slot into the index the item holds after the move. The two
same-row slots touching the dragged item both mean "stay", since taking it out shifts every later slot down by one. A
cross-row drop can be refused when the target is at `capacity` (a pane's tab cap); a reorder never is.

## The overlay (`ReorderDragOverlay.svelte`)

A see-through ghost copy that follows the pointer (locked to the row while over it, free and fainter off it; never
opaque, because it sits on the landing line and would hide it), a 2px accent line on the landing slot, and the cursor.
The ghost is dressed as the active tab (the accent band on top, the secondary surface), and a column's ghost wears the
same dress, so the two drags read as one system. Its layer covers the whole window for the length of the drag, which
keeps hover states and tooltips asleep and gives the "not allowed" cursor one owner. The `is-dragging` / `cannot-drop`
class names are the ones the contrast checker exempts as drag feedback. Under `prefers-reduced-motion` the ghost's
opacity change doesn't fade; the ghost itself tracks the pointer, which is direct manipulation, not animation.
