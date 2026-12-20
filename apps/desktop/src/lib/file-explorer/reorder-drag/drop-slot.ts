/**
 * Where a dragged item lands, as pure arithmetic over measured item edges. A tab in its
 * bar and a column header in Full view's header row both reorder through this.
 *
 * A row with `n` items has `n + 1` slots: slot `k` is the gap before item `k`, and slot
 * `n` is the end. The pointer picks a slot (`dropSlotAt`), the slot gets a line drawn on
 * it (`slotLineX`), and the slot becomes the index the item holds once moved
 * (`resolveDrop`). The callers feed these from the DOM or from their layout.
 */

/** One item's horizontal extent, in viewport px. */
export interface ItemSpan {
  left: number
  right: number
}

/**
 * The slot under `pointerX`: an item's left half lands before it, its right half after it.
 * Everything past the last item's middle (a tab bar's empty strip and "+" button) is the
 * append slot.
 */
export function dropSlotAt(pointerX: number, items: readonly ItemSpan[]): number {
  let slot = 0
  for (const item of items) {
    if (pointerX <= (item.left + item.right) / 2) break
    slot++
  }
  return slot
}

/** The x of the line marking `slot`: an item edge at either end, the middle of the gap otherwise. */
export function slotLineX(slot: number, items: readonly ItemSpan[], rowLeft: number): number {
  if (items.length === 0) return rowLeft
  if (slot <= 0) return items[0].left
  if (slot >= items.length) return items[items.length - 1].right
  return (items[slot - 1].right + items[slot].left) / 2
}

export interface DropQuery {
  /** Slot in the TARGET row, counted with the dragged item still in place for a same-row drag. */
  slot: number
  /** The dragged item's index in its own row. */
  sourceIndex: number
  targetCount: number
  /** The drop is in the row the item came from (a reorder), not another one. */
  sameRow: boolean
  /** The most items a row takes (a pane's tab cap); a reorder ignores it. */
  capacity: number
}

export type DropResolution = { kind: 'move'; toIndex: number } | { kind: 'unchanged' } | { kind: 'refused' }

/**
 * What releasing on `slot` does. `toIndex` is the index the item holds AFTER the move,
 * counted with it taken out of its own row. A full row is the only refusal.
 */
export function resolveDrop(query: DropQuery): DropResolution {
  const { slot, sourceIndex, targetCount, sameRow, capacity } = query
  if (sameRow) {
    // Taking the item out shifts every later slot down by one, so the two slots that
    // touch it (its own and the one right after) both mean "stay".
    const toIndex = slot > sourceIndex ? slot - 1 : slot
    return toIndex === sourceIndex ? { kind: 'unchanged' } : { kind: 'move', toIndex }
  }
  if (targetCount >= capacity) return { kind: 'refused' }
  return { kind: 'move', toIndex: slot }
}
