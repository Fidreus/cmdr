/**
 * Stranded-focus guard: when the focused element leaves the page under it (an `{#if}` drops it)
 * and focus falls to `<body>`, put focus home (`focusHome()`, the focused pane's list).
 *
 * Without it, keys reach no pane until `Tab`: the corner hourglass (`IndexingStatusIndicator`, a
 * tab stop) unmounts when indexing finishes, and a person who clicked it is left with dead
 * arrows. `file-explorer/views/list-focus.svelte.ts` does the same for a list that unmounts;
 * this covers every other element, so no component has to remember to.
 *
 * It stays out of an overlay's way: with a dialog, a menu, or the command palette mounted, that
 * overlay owns focus (its trap, or its `restoreFocus` on close). The check runs in a task after
 * the focus loss, so an overlay closing in the same flush has already restored focus, and the
 * guard finds focus off `<body>` and does nothing. Also nothing while the window isn't focused,
 * while Quick Look's panel holds the keys, or in a window with no home (`focusHome()` is false).
 *
 * Triggers: `focusout` (Blink and, by the watchdog's logs, WebKit fire it as the focused element
 * is removed; unverified in a probe), plus a `keydown` fallback, so an engine that fires nothing
 * on removal (happy-dom) costs one key, not a dead keyboard.
 * `focus-watchdog.ts` still warns for what this can't fix (focus on `<body>` with the element
 * still on the page).
 */

import { quickLookState } from '#lib/file-explorer/quick-look/quick-look-state.svelte.js'
import { focusHome } from '#lib/ui/focus-restore.js'

/** Overlays that own focus while mounted: dialogs (the palette is one), house menus, command menus. */
const FOCUS_OWNER_SELECTOR = '[role="dialog"], [role="alertdialog"], [data-menu], [data-command-menu]'

let installed = false
let lastFocused: Element | null = null
let pending: number | null = null

/** Puts focus home if `lost` left the page and focus fell to `<body>`; true when it did. */
export function rehomeIfStranded(lost: Element): boolean {
  if (lost.isConnected) return false
  const active = document.activeElement
  if (active !== null && active !== document.body) return false
  if (!document.hasFocus() || quickLookState.isOpen) return false
  if (document.querySelector(FOCUS_OWNER_SELECTOR) !== null) return false
  return focusHome()
}

function onFocusIn(event: FocusEvent): void {
  if (event.target instanceof Element && event.target !== document.body) lastFocused = event.target
}

function onFocusOut(event: FocusEvent): void {
  const lost = event.target
  if (!(lost instanceof Element)) return
  // A task, not now: the engine may fire `focusout` before the node is detached, and a closing
  // overlay's own restore runs in the same flush.
  if (pending !== null) window.clearTimeout(pending)
  pending = window.setTimeout(() => {
    pending = null
    rehomeIfStranded(lost)
  }, 0)
}

function onKeyDown(): void {
  if (lastFocused !== null) rehomeIfStranded(lastFocused)
}

/** Installs the guard. Idempotent. Main window only (from its layout's `onMount`). */
export function initStrandedFocusGuard(): void {
  if (installed) return
  installed = true
  document.addEventListener('focusin', onFocusIn, true)
  document.addEventListener('focusout', onFocusOut, true)
  document.addEventListener('keydown', onKeyDown, true)
}

/** Test-only: remove the listeners and forget state. */
export function _resetForTests(): void {
  document.removeEventListener('focusin', onFocusIn, true)
  document.removeEventListener('focusout', onFocusOut, true)
  document.removeEventListener('keydown', onKeyDown, true)
  if (pending !== null) window.clearTimeout(pending)
  pending = null
  lastFocused = null
  installed = false
}
