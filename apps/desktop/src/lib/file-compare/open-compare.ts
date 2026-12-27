import { LogicalPosition } from '@tauri-apps/api/dpi'

import { readMainRect, readMonitors, resolveViewerRect } from '#lib/window-positioning.js'
import { getMessage } from '#lib/intl/messages.svelte.js'
import { reportWindowMaterial, themeCreationFill } from '#lib/child-window-material.js'
import type { CompareWindowInput } from './compare-inputs'

const COMPARE_WIDTH = 1100
const COMPARE_HEIGHT = 700

/** The URL a compare window loads: both files and the volumes they live on, percent-encoded. */
export function compareWindowUrl(left: CompareWindowInput, right: CompareWindowInput): string {
  const params = [
    ['left', left.path],
    ['leftVolume', left.volumeId],
    ['right', right.path],
    ['rightVolume', right.volumeId],
    ...(left.version === undefined ? [] : [['leftVersion', left.version]]),
    ...(right.version === undefined ? [] : [['rightVersion', right.version]]),
  ]
  return `/compare?${params.map(([key, value]) => `${key}=${encodeURIComponent(value)}`).join('&')}`
}

/**
 * Monotonic per-session counter for cascading compare windows (reset on app launch). Wraps
 * inside the cascade, so a long session doesn't march windows off the screen.
 */
let cascadeIndex = 0
/** Counts the windows this webview opened, so two in the same millisecond (a double ⇧F3) still get their own label. */
let openCount = 0

/**
 * Opens a "Compare by content" window for two files. Several can be open at once. Each side's
 * `volumeId` is the volume its file lives on (`'root'` for the local drive), so a file inside a
 * `.zip` on a remote parent is read through that volume. The window opens both files itself
 * (`compare_open`), so a slow side shows its progress there, never here.
 */
export async function openCompareWindow(left: CompareWindowInput, right: CompareWindowInput): Promise<void> {
  const { WebviewWindow } = await import('@tauri-apps/api/webviewWindow')
  const { decorateChildWindowTitle, isE2eRun, orderChildWindowToBackInE2e } = await import('#lib/app-mode.js')
  const { scheduleShowFallback } = await import('#lib/child-window-show.js')

  // A unique label per compare instance, matched by the `compare-*` capability: the time, plus a count for
  // two opens in the same millisecond, which would otherwise collide and the second window fail to open.
  openCount++
  const label = `compare-${String(Date.now())}-${String(openCount)}`

  // E2E suites open child windows repeatedly; stealing OS focus each time makes the host machine
  // unusable while tests run (the plugin reaches the webview over a Unix socket instead).
  const isE2e = isE2eRun()

  // Cascade from main's top-left so several windows don't pile up. Falls back to Tauri's
  // `center: true` if main isn't open.
  const [main, monitors] = await Promise.all([readMainRect(), readMonitors()])
  const size = { width: COMPARE_WIDTH, height: COMPARE_HEIGHT }
  // The viewer's rule with no saved frame: cascade from main, kept on a connected monitor.
  const rect = resolveViewerRect({ size, main, monitors, saved: null, openViewers: 0, cascadeIndex })
  if (main) cascadeIndex++

  const creationFill = themeCreationFill()
  const win = new WebviewWindow(label, {
    url: compareWindowUrl(left, right),
    // Until the page knows both names, the window carries this generic one.
    title: decorateChildWindowTitle(getMessage('compare.window.fallbackTitle')),
    width: COMPARE_WIDTH,
    height: COMPARE_HEIGHT,
    minWidth: 640,
    minHeight: 360,
    ...(rect ? { x: rect.x, y: rect.y } : { center: true }),
    resizable: true,
    minimizable: true,
    maximizable: true,
    closable: true,
    focus: !isE2e,
    // Created hidden; the page shows it, sliding in, once it's ready (`#lib/child-window-show`).
    visible: isE2e,
    // The viewer's overlay title bar, with the same traffic-light position (`tauri.macos.conf.json`).
    titleBarStyle: 'overlay',
    trafficLightPosition: new LogicalPosition(9, 17),
    hiddenTitle: true,
    // A theme's opaque background, so the window shows no frame of the house color.
    ...creationFill,
  })
  reportWindowMaterial(label, true, creationFill.backgroundColor ?? null)
  if (!isE2e) scheduleShowFallback(label)
  // E2E: push the window behind everything so a run's windows don't pop in front of the developer's work.
  void orderChildWindowToBackInE2e(win)
}
