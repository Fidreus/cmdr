/**
 * Tells the Rust side which pane has the focus, however it moved: a click, Tab, a volume picked in the
 * other pane, an MCP navigation. Ask Cmdr's "this folder" and every MCP tool called without a pane go
 * by it, so a stale one points them at the pane the person has left.
 *
 * ❗ It follows the store, ❌ never the places that move the focus: there are about ten, and one that
 * forgets shows nowhere on screen.
 */

import { updateFocusedPane } from '#lib/tauri-commands/index.js'
import { getAppLogger } from '#lib/logging/logger.js'

const log = getAppLogger('fileExplorer')

export interface FocusedPaneMirrorDeps {
  /** Until the last run's focus is restored, the store holds a default. Reactive. */
  getInitialized: () => boolean
  /** Reactive. */
  getFocusedPane: () => 'left' | 'right'
}

/** Call synchronously during component init, for its effect. */
export function initFocusedPaneMirror(deps: FocusedPaneMirrorDeps): void {
  let wanted: 'left' | 'right' | null = null
  let isSending = false

  /** One call at a time, and the newest focus last: two on their way at once could arrive swapped. */
  async function send(): Promise<void> {
    if (isSending) return
    isSending = true
    while (wanted !== null) {
      const pane = wanted
      wanted = null
      try {
        await updateFocusedPane(pane)
      } catch (error) {
        log.warn("Couldn't tell the backend which pane is focused: {error}", { error })
      }
    }
    isSending = false
  }

  $effect(() => {
    const pane = deps.getFocusedPane()
    if (!deps.getInitialized()) return
    wanted = pane
    void send()
  })
}
