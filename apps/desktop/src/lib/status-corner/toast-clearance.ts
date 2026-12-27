/**
 * Keeps the top toast stack clear of the status corner. Both sit in the window's top-right corner, and the corner's
 * box grows with its members, the app zoom, and the macOS text size, so no fixed offset clears it: at 125% the
 * "Still running in the background" toast covered the copy's progress chip and ate its click. The corner publishes
 * its real bottom edge (viewport px) as `--titlebar-status-corner-bottom` on `:root`, and `ToastContainer.svelte` starts the
 * stack below it.
 */

export const STATUS_CORNER_BOTTOM_VAR = '--titlebar-status-corner-bottom'

/**
 * How much of the window's width the corner takes, from its left edge to the window's right one, so the title makes way
 * (`routes/(main)/+page.svelte`): centered over the whole window, it ran under the corner in a narrow one.
 */
export const STATUS_CORNER_INSET_VAR = '--titlebar-status-corner-inset'

/**
 * The corner whose edge the variable holds. The page swaps one corner for another as the main-menu button comes and
 * goes (`StatusCorner.svelte`'s `placement`), and the outgoing one's stop may run after the incoming one published.
 */
let owner: HTMLElement | null = null

/**
 * Publishes `corner`'s bottom edge while it lives, following its size. Returns the stop, which clears the variable
 * unless a newer corner has taken it over.
 */
export function publishCornerBottom(corner: HTMLElement): () => void {
  const root = corner.ownerDocument.documentElement
  owner = corner
  const publish = () => {
    if (owner !== corner) return
    const { bottom, left } = corner.getBoundingClientRect()
    root.style.setProperty(STATUS_CORNER_BOTTOM_VAR, `${String(bottom)}px`)
    root.style.setProperty(STATUS_CORNER_INSET_VAR, `${String(Math.max(0, root.clientWidth - left))}px`)
  }
  publish()
  // A member appearing, a zoom, or a text-size change resizes the corner; that's every way its bottom moves.
  // eslint-disable-next-line no-restricted-syntax -- publishes variables only the toasts and the title read, never the corner
  const observer = typeof ResizeObserver === 'function' ? new ResizeObserver(publish) : undefined
  observer?.observe(corner)
  return () => {
    observer?.disconnect()
    if (owner !== corner) return
    owner = null
    root.style.removeProperty(STATUS_CORNER_BOTTOM_VAR)
    root.style.removeProperty(STATUS_CORNER_INSET_VAR)
  }
}
