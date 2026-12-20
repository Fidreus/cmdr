/**
 * The pointer half of a reorder drag, shared by the tab bar and Full view's column
 * header: a primary-button press becomes a drag after a few px of travel, every move after
 * that is reported, and the drag ends in exactly one `drop` or `end`. What a position
 * MEANS (which slot, what moves) is the caller's; this owns only the gesture.
 *
 * Pointer events on `window`, ❌ never HTML5 drag and drop: Tauri's native file-drop
 * handler owns that channel (`../drag/drag-drop-controller.svelte.ts`, which is for FILE
 * drags).
 *
 * The parts that are easy to get wrong live here once: Escape, the window losing focus,
 * and `pointercancel` cancel; the `click` a browser fires after a drag's release is
 * swallowed (or the drop would also click the tab or sort the column); and a release the
 * window never saw can't leave that swallow armed. `DETAILS.md` has the why of each.
 */

/** How far the pointer travels, in px, before a press is a drag and no longer a click. */
export const DRAG_THRESHOLD_PX = 5

/** A pointer position in viewport px. */
export interface PointerPoint {
  x: number
  y: number
}

export interface PointerDragHandlers {
  /** The pointer moved: once on crossing the threshold (the drag's start), then on every move. */
  move: (point: PointerPoint) => void
  /** Released while dragging, where the pointer let go. The session is already over. */
  drop: (point: PointerPoint) => void
  /**
   * Ended without a drop: released under the threshold (a click), Escape, the window
   * losing focus, `pointercancel`, a release the window never saw, or a newer press.
   */
  end: () => void
}

export interface PointerDragSession {
  /** Tracks a press. A press on anything but the primary button is ignored. Replaces any session in progress. */
  begin: (event: PointerEvent, handlers: PointerDragHandlers) => void
  /** The press has become a drag (past the threshold, not yet ended). Not reactive. */
  readonly isDragging: boolean
  destroy: () => void
}

interface Press {
  pointerId: number
  startX: number
  startY: number
  handlers: PointerDragHandlers
  dragging: boolean
}

export function createPointerDragSession(options: { thresholdPx?: number } = {}): PointerDragSession {
  const thresholdPx = options.thresholdPx ?? DRAG_THRESHOLD_PX
  let press: Press | null = null
  /**
   * A drag was cancelled with the button still down. The release that follows lands on
   * whatever is under the pointer, often the thing that was grabbed, and would click it.
   */
  let awaitingRelease = false
  let listening = false
  let removeClickSwallower: (() => void) | null = null

  function handlePointerMove(event: PointerEvent): void {
    if (!press || event.pointerId !== press.pointerId) return
    // No button down means the release happened where the window couldn't see it.
    if (event.buttons === 0) {
      stop()
      return
    }
    if (!press.dragging) {
      const travelled = Math.hypot(event.clientX - press.startX, event.clientY - press.startY)
      if (travelled < thresholdPx) return
      press.dragging = true
    }
    press.handlers.move({ x: event.clientX, y: event.clientY })
  }

  function handlePointerUp(event: PointerEvent): void {
    if (awaitingRelease) {
      swallowNextClick()
      stop()
      return
    }
    if (!press || event.pointerId !== press.pointerId) return
    const current = press
    if (!current.dragging) {
      stop()
      return
    }
    press = null
    stop()
    swallowNextClick()
    current.handlers.drop({ x: event.clientX, y: event.clientY })
  }

  /** Ends the drag with nothing changed. The button is still down, so the release is still owed. */
  function cancelKeepingRelease(): void {
    const current = press
    if (current?.dragging === true) {
      press = null
      awaitingRelease = true
      current.handlers.end()
    } else {
      stop()
    }
  }

  /**
   * A new press while a release is still owed means that release went elsewhere (the
   * user switched apps mid-drag and let go there). Without this, the stale wait would
   * swallow the next real click.
   */
  function handlePointerDown(): void {
    if (awaitingRelease) stop()
  }

  function handleKeyDown(event: KeyboardEvent): void {
    if (event.key !== 'Escape' || press?.dragging !== true) return
    // The drag owns this Escape: nothing else in the app should also act on it.
    event.preventDefault()
    event.stopImmediatePropagation()
    cancelKeepingRelease()
  }

  /**
   * The `click` a browser fires after the release would act on what was grabbed (switch
   * to the tab, sort by the column). One capture-phase listener eats it; the timer takes
   * the listener back down when no click comes (a release elsewhere produces none).
   */
  function swallowNextClick(): void {
    removeClickSwallower?.()
    const swallow = (event: MouseEvent): void => {
      event.stopImmediatePropagation()
      event.preventDefault()
      remove()
    }
    const timer = setTimeout(() => {
      remove()
    }, 0)
    const remove = (): void => {
      clearTimeout(timer)
      window.removeEventListener('click', swallow, true)
      removeClickSwallower = null
    }
    window.addEventListener('click', swallow, true)
    removeClickSwallower = remove
  }

  function listen(): void {
    if (listening) return
    listening = true
    window.addEventListener('pointerdown', handlePointerDown, true)
    window.addEventListener('pointermove', handlePointerMove)
    window.addEventListener('pointerup', handlePointerUp)
    window.addEventListener('pointercancel', stop)
    window.addEventListener('blur', cancelKeepingRelease)
    // Capture, so the drag hears Escape before any handler that would stop it on the way down.
    window.addEventListener('keydown', handleKeyDown, true)
  }

  /** Forgets the press (telling its owner, unless it already dropped) and stops listening. */
  function stop(): void {
    const current = press
    press = null
    awaitingRelease = false
    if (listening) {
      listening = false
      window.removeEventListener('pointerdown', handlePointerDown, true)
      window.removeEventListener('pointermove', handlePointerMove)
      window.removeEventListener('pointerup', handlePointerUp)
      window.removeEventListener('pointercancel', stop)
      window.removeEventListener('blur', cancelKeepingRelease)
      window.removeEventListener('keydown', handleKeyDown, true)
    }
    current?.handlers.end()
  }

  return {
    begin: (event, handlers) => {
      if (event.button !== 0 || !event.isPrimary) return
      stop()
      press = { pointerId: event.pointerId, startX: event.clientX, startY: event.clientY, handlers, dragging: false }
      listen()
    },
    get isDragging() {
      return press?.dragging === true
    },
    destroy: () => {
      stop()
      removeClickSwallower?.()
    },
  }
}
