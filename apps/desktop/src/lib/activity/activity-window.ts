/**
 * The AI activity window's opener: a singleton glass utility window, a sibling of the operation
 * queue (`#lib/file-operations/queue/queue-window`), which it mirrors call for call.
 *
 * It runs on the MAIN window, which holds the window-creation and monitor perms
 * (`docs/guides/adding-a-window.md`); the activity window's own capability file
 * (`capabilities/activity.json`) grants only what its page calls. Every opener in the app (the
 * rail, the status corner, the View menu, the palette) reaches the main window's copy of this
 * function.
 */

import { WebviewWindow } from '@tauri-apps/api/webviewWindow'
import { LogicalPosition } from '@tauri-apps/api/dpi'
import { Effect, EffectState } from '@tauri-apps/api/window'
import { getShouldReduceTransparency, raiseChildWindow } from '#lib/tauri-commands/index.js'
import { getAppLogger } from '#lib/logging/logger.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { getEffectiveScale } from '#lib/text-size.svelte.js'
import { decorateChildWindowTitle, isE2eRun, orderChildWindowToBackInE2e } from '#lib/app-mode.js'
import { readMainRect, readMonitors, readSavedRect, resolveChildPosition } from '#lib/window-positioning.js'
import { scheduleShowFallback } from '#lib/child-window-show.js'
import { childWindowEffects, childWindowMaterial, reportWindowMaterial } from '#lib/child-window-material.js'

const log = getAppLogger('activity')

export const ACTIVITY_WINDOW_LABEL = 'activity'

/** Base (scale = 1) size. Wide on purpose: a row carries a title, who did it, a status tag, and
 *  a full path or the model's reason under it, and the card chose a window over the rail for
 *  exactly that room. The minimum still fits the filter chips on two lines. */
const BASE_WIDTH = 880
const BASE_HEIGHT = 600
const MIN_WIDTH = 560
const MIN_HEIGHT = 320

async function readReduceTransparency(): Promise<boolean> {
  try {
    return await getShouldReduceTransparency()
  } catch (error) {
    log.warn('Failed to read reduce-transparency; opening opaque: {error}', { error })
    return true
  }
}

/**
 * Opens the AI activity window, or raises it if it's already open. `raiseChildWindow` restores a
 * minimized or hidden one too, which `setFocus()` silently refuses to touch.
 *
 * Every Tauri call is awaited in try/catch with a `log.warn`: window perms fail SILENTLY.
 */
export async function openActivityWindow(): Promise<void> {
  // E2E re-opens windows many times; stealing OS focus each time makes the host unusable.
  const takesFocus = !isE2eRun()

  try {
    const existing = await WebviewWindow.getByLabel(ACTIVITY_WINDOW_LABEL)
    if (existing) {
      log.info('Raising the existing AI activity window')
      if (takesFocus) await raiseChildWindow(ACTIVITY_WINDOW_LABEL)
      return
    }
  } catch (error) {
    log.warn('Failed to raise the existing AI activity window: {error}', { error })
    return
  }

  log.info('Creating the AI activity window')

  const scale = getEffectiveScale()
  const width = BASE_WIDTH * scale
  const height = BASE_HEIGHT * scale

  const [main, monitors, saved] = await Promise.all([
    readMainRect(),
    readMonitors(),
    readSavedRect(ACTIVITY_WINDOW_LABEL),
  ])
  const rect = main ? resolveChildPosition({ size: { width, height }, main, monitors, saved }) : null

  const { glass, backgroundColor, themeFill } = await childWindowMaterial(readReduceTransparency)

  const win = new WebviewWindow(ACTIVITY_WINDOW_LABEL, {
    url: '/activity',
    title: decorateChildWindowTitle(tString('activity.windowTitle')),
    width: rect?.width ?? width,
    height: rect?.height ?? height,
    minWidth: MIN_WIDTH * scale,
    minHeight: MIN_HEIGHT * scale,
    ...(rect ? { x: rect.x, y: rect.y } : { center: true }),
    resizable: true,
    minimizable: true,
    closable: true,
    decorations: true,
    focus: takesFocus,
    // Created hidden; the page slides it in once it's ready (`#lib/child-window-show`).
    visible: !takesFocus,
    transparent: glass,
    backgroundColor,
    titleBarStyle: 'overlay',
    hiddenTitle: true,
    trafficLightPosition: new LogicalPosition(9, 17),
  })
  reportWindowMaterial(ACTIVITY_WINDOW_LABEL, !glass, themeFill)

  // A refused creation doesn't throw: it arrives afterwards as `tauri://error`.
  void win.once('tauri://error', (event) => {
    log.warn("Couldn't create the AI activity window: {error}", { error: event.payload })
  })
  if (takesFocus) scheduleShowFallback(ACTIVITY_WINDOW_LABEL)

  // The material goes on after creation (the `windowEffects` option drops silently in this Tauri
  // version), like the queue's: the same utility-panel material, for a sibling window.
  if (glass) {
    void win.once('tauri://created', () => {
      void win
        .setEffects({
          effects: childWindowEffects(Effect.UnderWindowBackground),
          state: EffectState.FollowsWindowActiveState,
          radius: 16,
        })
        .catch((error: unknown) => {
          log.warn('Failed to apply the AI activity window effects: {error}', { error })
        })
    })
  }

  void orderChildWindowToBackInE2e(win)
}
