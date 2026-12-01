/**
 * Scroll space for virtual lists longer than the browser can lay out. One source for
 * `ColumnList` (vertical rows) and the file panes' Full (vertical) and Brief (horizontal)
 * views: past `MAX_SCROLL_EXTENT_PX` the scroll content stays at the cap and one scrolled
 * pixel moves `ratio` virtual ones. Plain functions of numbers, so the math is unit-testable
 * without a layout engine. DETAILS.md § "Virtual scrolling".
 */

/**
 * The longest scroll content a virtual list lays out along its scroll axis, in CSS pixels.
 * WebKit stores layout lengths as 1/64 px in an int32, so a box past 2^25 px (33,554,432) is
 * silently clamped: at a 23.6 px row, every row past about 1,421,000 sat beyond the
 * scrollbar's reach (verified on macOS 27.0.1 WKWebView, a Swift probe padding a scroller to
 * 47.2M px read `scrollHeight` 33,554,432 and a max `scrollTop` 33,554,032, 2026-11-07). A list
 * longer than this scrolls through `scrollMapping`'s scaled position instead. Kept under the
 * cap with room for the drawn items and rounding.
 */
export const MAX_SCROLL_EXTENT_PX = 32_000_000

/** How a list's scroll position maps onto its items. */
export interface ScrollMapping {
  /** The scroll content's length along the scroll axis, in CSS pixels: every item's, or the cap. */
  contentSize: number
  /** Virtual pixels per scrolled pixel: 1 while the items fit under the cap, more past it. */
  ratio: number
}

/**
 * The scroll content's length and its scale. A list that fits lays out every item's pixel
 * (ratio 1). Past `MAX_SCROLL_EXTENT_PX`, the content is the cap and one scrolled pixel moves
 * `ratio` virtual ones, mapped so the scroller's last position shows the list's end:
 * (virtual size − viewport) / (cap − viewport). `viewportSize` is how much of the content the
 * scroller's last position shows, so a gutter after the items comes off it.
 */
export function scrollMapping({
  virtualSize,
  viewportSize,
}: {
  virtualSize: number
  viewportSize: number
}): ScrollMapping {
  if (virtualSize <= MAX_SCROLL_EXTENT_PX || viewportSize >= MAX_SCROLL_EXTENT_PX) {
    return { contentSize: virtualSize, ratio: 1 }
  }
  const viewport = Math.max(0, viewportSize)
  return {
    contentSize: MAX_SCROLL_EXTENT_PX,
    ratio: (virtualSize - viewport) / (MAX_SCROLL_EXTENT_PX - viewport),
  }
}

/**
 * Where the drawn window starts in the scroll content, for an item that starts at
 * `virtualStart` virtual pixels: `virtualStart − (scrollOffset × ratio − scrollOffset)`. With
 * ratio 1 that's `virtualStart` itself. Scaled, it can be negative near the start (the first
 * drawn item already scrolled partly out), and it's snapped to WebKit's 1/64 px layout unit: a
 * difference of floats can land a hair off zero, and `String()` writes 1.4e-8 in exponent form,
 * which CSS rejects.
 */
export function windowStart({
  virtualStart,
  scrollOffset,
  ratio,
}: {
  virtualStart: number
  scrollOffset: number
  ratio: number
}): number {
  if (ratio === 1) return virtualStart
  return toLayoutUnit(virtualStart - (scrollOffset * ratio - scrollOffset))
}

/** Snaps a length to WebKit's layout unit, 1/64 px, which also keeps it out of exponent notation. */
export function toLayoutUnit(px: number): number {
  return Math.round(px * 64) / 64
}

/**
 * The scroll offset that brings the item spanning `[itemStart, itemEnd)` virtual pixels fully
 * into view, or `undefined` if it already is. It aligns an item before the viewport to the
 * viewport's start, and one past it to the viewport's end; the answer is a real scroll
 * position (virtual ÷ `ratio`).
 *
 * Scaled, the answer rounds toward the item (down for a start, up for an end): WebKit keeps
 * scroll positions in whole pixels, and a fraction rounded the wrong way would leave up to
 * `ratio` virtual pixels of the item clipped. Unscaled answers stay exact.
 */
export function revealScrollOffset({
  itemStart,
  itemEnd,
  scrollOffset,
  viewportSize,
  ratio = 1,
}: {
  itemStart: number
  itemEnd: number
  scrollOffset: number
  viewportSize: number
  ratio?: number
}): number | undefined {
  const virtualOffset = scrollOffset * ratio
  if (itemStart < virtualOffset) return ratio === 1 ? itemStart : Math.floor(itemStart / ratio + ROUNDING_SLACK)
  if (itemEnd > virtualOffset + viewportSize) {
    const target = (itemEnd - viewportSize) / ratio
    return ratio === 1 ? target : Math.ceil(target - ROUNDING_SLACK)
  }
  return undefined
}

/** Float noise a whole-pixel rounding ignores, so `31,999,800.000000004` stays `31,999,800`. */
const ROUNDING_SLACK = 1e-6
