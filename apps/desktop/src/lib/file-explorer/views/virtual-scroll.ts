// Shared virtual scrolling calculations for file lists
// Used by both BriefList (horizontal) and FullList (vertical)
//
// Past the browser's layout cap (`MAX_SCROLL_EXTENT_PX`) the scroll content stays at the cap
// and the scroll offset is a scaled stand-in for the items' own (`#lib/ui/scaled-scroll.ts`,
// shared with `ColumnList`). Every function here takes the REAL scroll offset; `virtualOffset`
// and `ratio` on the window say where that lands among the items.

import { revealScrollOffset, scrollMapping, windowStart } from '#lib/ui/scaled-scroll'

export interface VirtualScrollConfig {
  /** Scroll direction */
  direction: 'vertical' | 'horizontal'
  /** Size of each item (row height for vertical, column width for horizontal) */
  itemSize: number
  /** Number of buffer items above/below (or left/right) viewport */
  bufferSize: number
  /** Container size in pixels (height for vertical, width for horizontal) */
  containerSize: number
  /** Current scroll offset (scrollTop for vertical, scrollLeft for horizontal) */
  scrollOffset: number
  /** Total number of items */
  totalItems: number
  /**
   * Scroll content after the items that the scroller's last position also shows (a bottom
   * gutter), so a scaled list still ends with its last item above it. Default 0.
   */
  trailingGutter?: number
}

export interface VirtualWindow {
  /** First visible item index (with buffer) */
  startIndex: number
  /** Last visible item index (exclusive, with buffer) */
  endIndex: number
  /** Number of visible items (including buffer) */
  visibleCount: number
  /** Size of the scroll content (height or width): every item's, or the cap past it */
  totalSize: number
  /** Offset for the visible window (translateY or translateX); negative near a scaled list's start */
  offset: number
  /** The scroll offset among the items, in virtual pixels: `scrollOffset × ratio` */
  virtualOffset: number
  /** Virtual pixels per scrolled pixel: 1 under the cap, more past it */
  ratio: number
}

/**
 * Calculates the virtual window for rendering.
 * Returns the range of items to render and positioning info.
 */
export function calculateVirtualWindow(config: VirtualScrollConfig): VirtualWindow {
  const { itemSize, bufferSize, containerSize, scrollOffset, totalItems, trailingGutter = 0 } = config

  const mapping = scrollMapping({ virtualSize: totalItems * itemSize, viewportSize: containerSize - trailingGutter })
  const virtualOffset = scrollOffset * mapping.ratio

  // Calculate the first visible item (before buffer)
  const firstVisibleIndex = Math.floor(virtualOffset / itemSize)

  // Apply buffer before
  const startIndex = Math.max(0, firstVisibleIndex - bufferSize)

  // Calculate how many items fit in the container
  const itemsInView = Math.ceil(containerSize / itemSize)

  // Total visible count including buffer on both sides
  const visibleCount = itemsInView + bufferSize * 2

  // End index (clamped to total items)
  const endIndex = Math.min(startIndex + visibleCount, totalItems)

  return {
    startIndex,
    endIndex,
    visibleCount: endIndex - startIndex,
    totalSize: mapping.contentSize,
    offset: windowStart({ virtualStart: startIndex * itemSize, scrollOffset, ratio: mapping.ratio }),
    virtualOffset,
    ratio: mapping.ratio,
  }
}

/**
 * Calculates the scroll position needed to bring an item into view.
 * Returns undefined if the item is already visible. `ratio` is the window's, for a scaled list.
 */
export function getScrollToPosition(
  index: number,
  itemSize: number,
  scrollOffset: number,
  containerSize: number,
  ratio = 1,
): number | undefined {
  return revealScrollOffset({
    itemStart: index * itemSize,
    itemEnd: (index + 1) * itemSize,
    scrollOffset,
    viewportSize: containerSize,
    ratio,
  })
}

/**
 * Variable-size variant of `calculateVirtualWindow`.
 *
 * Where the uniform version derives positions from `index * itemSize`, this
 * variant takes a `prefixSums` array of length `totalItems + 1` where
 * `prefixSums[i]` is the cumulative size of items `[0..i)`. That makes
 * `prefixSums[0] = 0` and `prefixSums[totalItems]` the total content size.
 *
 * Used by BriefList's shrink-wrapped columns where each column has its own
 * measured width. FullList still uses the uniform `calculateVirtualWindow`.
 */
export function calculateVirtualWindowVariable(
  prefixSums: number[],
  bufferSize: number,
  containerSize: number,
  scrollOffset: number,
  totalItems: number,
): VirtualWindow {
  if (prefixSums.length !== totalItems + 1) {
    throw new Error(
      `calculateVirtualWindowVariable: prefixSums.length (${String(prefixSums.length)}) must equal totalItems + 1 (${String(totalItems + 1)})`,
    )
  }

  if (totalItems === 0) {
    return {
      startIndex: 0,
      endIndex: 0,
      visibleCount: 0,
      totalSize: 0,
      offset: 0,
      virtualOffset: 0,
      ratio: 1,
    }
  }

  const mapping = scrollMapping({ virtualSize: prefixSums[totalItems], viewportSize: containerSize })
  const virtualOffset = scrollOffset * mapping.ratio

  // Binary search for the largest i in [0, totalItems) such that prefixSums[i] <= virtualOffset.
  // That's the first column whose left edge is at or before the viewport's left edge, i.e. the
  // first visible column (it may extend right into the viewport even if it starts before it).
  let lo = 0
  let hi = totalItems
  while (lo < hi) {
    const mid = (lo + hi + 1) >>> 1
    if (prefixSums[mid] <= virtualOffset) {
      lo = mid
    } else {
      hi = mid - 1
    }
  }
  const firstVisibleIndex = lo

  // Walk forward from firstVisibleIndex to find the smallest j >= firstVisibleIndex such that
  // prefixSums[j] >= virtualOffset + containerSize. That's the exclusive end of the visible range.
  // For typical layouts (a few visible columns), linear walk is faster than binary search.
  const viewportEnd = virtualOffset + containerSize
  let lastVisibleEnd = firstVisibleIndex
  while (lastVisibleEnd < totalItems && prefixSums[lastVisibleEnd] < viewportEnd) {
    lastVisibleEnd++
  }

  // Apply buffer on both sides: clamp independently so the right-edge buffer expansion is not
  // limited by the (possibly clamped) left-edge buffer. This is the off-by-buffer bug guard:
  // computing end as `startIndex + visibleCount + 2 * bufferSize` would underestimate the right
  // edge whenever `firstVisibleIndex - bufferSize` clamps to 0, because the "lost" left buffer
  // would shrink the right buffer too.
  const startIndex = Math.max(0, firstVisibleIndex - bufferSize)
  const endIndex = Math.min(totalItems, lastVisibleEnd + bufferSize)

  return {
    startIndex,
    endIndex,
    visibleCount: endIndex - startIndex,
    totalSize: mapping.contentSize,
    offset: windowStart({ virtualStart: prefixSums[startIndex], scrollOffset, ratio: mapping.ratio }),
    virtualOffset,
    ratio: mapping.ratio,
  }
}

/**
 * Variable-size variant of `getScrollToPosition`.
 *
 * Returns the scroll offset that brings item `index` into view, or `undefined` if it's already
 * fully visible. Uses `prefixSums[index]` for the left edge and `prefixSums[index + 1]` for the
 * right edge. `ratio` is the window's, for a scaled list.
 */
export function getScrollToPositionVariable(
  prefixSums: number[],
  index: number,
  scrollOffset: number,
  containerSize: number,
  ratio = 1,
): number | undefined {
  if (index < 0 || index >= prefixSums.length - 1) {
    throw new Error(
      `getScrollToPositionVariable: index ${String(index)} out of range [0, ${String(prefixSums.length - 1)})`,
    )
  }
  return revealScrollOffset({
    itemStart: prefixSums[index],
    itemEnd: prefixSums[index + 1],
    scrollOffset,
    viewportSize: containerSize,
    ratio,
  })
}
