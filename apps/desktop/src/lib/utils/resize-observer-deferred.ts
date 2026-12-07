/**
 * The house `ResizeObserver` for a callback that changes layout: it runs `onResize` in a task
 * after WebKit has finished delivering the round, ❌ never inside it.
 *
 * Writing state inside the callback that re-windows a list or mounts observed elements makes
 * WebKit report "ResizeObserver loop completed with undelivered notifications" on every frame of
 * a drag (the transfer tree, the compare window). A task after the round is one frame late at
 * worst, and, unlike an animation frame, still comes in a window that's behind another (WebKit
 * holds frames back from a hidden window). Every observation in one round, across all targets,
 * coalesces into ONE `onResize` call.
 *
 * The first callback only lands after the next layout, so callers seed their own measurement
 * synchronously. Returns the disconnect, which also drops a pending call. Without a
 * `ResizeObserver` (a test DOM), it observes nothing and returns a no-op.
 */
export function observeResizeDeferred(targets: Element | readonly Element[], onResize: () => void): () => void {
  if (typeof ResizeObserver === 'undefined') return () => undefined
  let pending: ReturnType<typeof setTimeout> | null = null
  // eslint-disable-next-line no-restricted-syntax -- the one deferred door this rule points to
  const observer = new ResizeObserver(() => {
    pending ??= setTimeout(() => {
      pending = null
      onResize()
    }, 0)
  })
  const list: readonly Element[] = targets instanceof Element ? [targets] : targets
  for (const target of list) observer.observe(target)
  return () => {
    observer.disconnect()
    if (pending !== null) clearTimeout(pending)
    pending = null
  }
}
