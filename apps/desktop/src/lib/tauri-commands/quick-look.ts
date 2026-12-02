// Quick Look event listeners. Typed `on*` wrappers over the `tauri-specta`
// `events.quickLookKey` / `events.quickLookClosed` helpers. The panel forwards
// keys it didn't want via `quick-look-key`; it fires `quick-look-closed` when
// it leaves the screen.

import { events } from '#lib/ipc/bindings.js'
import { listenEvent, listenVoidEvent } from './ipc-types'

/**
 * A keyboard event the Quick Look panel didn't want. The payload mirrors a DOM
 * `KeyboardEvent` (`key`, `code`, `shiftKey`, `metaKey`, `altKey`, `ctrlKey`)
 * so the FE can re-dispatch through the focused pane's navigation primitives.
 */
export const onQuickLookKey = listenEvent(() => events.quickLookKey)

/** The Quick Look panel left the screen (our `orderOut:`, the ✕ button, or Esc). */
export const onQuickLookClosed = listenVoidEvent(() => events.quickLookClosed)
