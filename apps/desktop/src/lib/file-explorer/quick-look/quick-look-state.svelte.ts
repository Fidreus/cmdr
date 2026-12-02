/**
 * Frontend state and event wiring for native Quick Look (macOS).
 *
 * Two listeners, both attached once when the main window mounts:
 *
 * - `quick-look-closed`: backend tells us the panel left the screen. Flip
 *   `isOpen` back to `false` so the next Shift+Space opens (instead of trying
 *   to close again).
 * - `quick-look-key`: backend forwards a key event the panel didn't want to
 *   handle. We route it through the focused pane's navigation primitives via
 *   `explorerRef.routePanelKey(payload)`. The Quick Look key goes to the
 *   keyboard dispatcher instead (so the central dedup sees it), and plain
 *   Space closes the panel.
 * - Escape or plain Space in the main window: a capture listener closes the
 *   panel while the main window still has key focus (the panel is opening, or
 *   a click moved focus back), so Space never toggles the selection instead.
 *
 * The state object is a module-level singleton (`quickLookState`). The
 * command dispatcher reads `isOpen` to choose between `quickLookOpen` and
 * `quickLookClose`, and the close listener flips it. Nothing here needs
 * cross-pane fanout, so a single shared instance is fine.
 *
 * See `apps/desktop/src-tauri/src/quick_look/CLAUDE.md` for the native side.
 *
 * v1 shows the cursor item only; multi-selection "carousel" mode (Finder-style
 * arrow-keys-between-selected) is deliberately not implemented in v1 — see
 * the matching note at the `numberOfPreviewItemsInPreviewPanel:` site in
 * `src-tauri/src/quick_look/controller.rs`.
 */

import { type UnlistenFn } from '@tauri-apps/api/event'

import { onQuickLookClosed, onQuickLookKey, quickLookClose } from '#lib/tauri-commands/index.js'
import type { QuickLookOutcome } from '#lib/ipc/bindings.js'
import { eventMatchesCommand } from '#lib/shortcuts/index.js'
import { isTextInputFocused } from '#lib/utils/text-input-focus.js'

import { showQuickLookTooLarge } from '#lib/file-explorer/quick-look/quick-look-too-large.js'

import type { ExplorerAPI } from '../../../routes/(main)/explorer-api'

export interface QuickLookKeyEventPayload {
  key: string
  code: string
  shiftKey: boolean
  metaKey: boolean
  altKey: boolean
  ctrlKey: boolean
  /** An auto-repeat of a held key, so a held Backspace can't repeat into `nav.parent` (`routeTypingKey`). */
  repeat: boolean
}

/**
 * Reactive open-state. The dispatcher in `command-dispatch.ts` reads this to
 * decide whether Shift+Space should open or close, and the `quick-look-closed`
 * event listener flips it back to `false` when the panel goes away.
 */
export const quickLookState = $state({ isOpen: false })

/**
 * The latest ask, read and written outside any effect, so not reactive.
 *
 * - `opening`: ⇧Space was pressed but nothing has shown yet. A copy-out (inside an archive,
 *   on a phone or server) can take seconds, and a cursor move meanwhile must OPEN the panel on
 *   the new row: a re-target of a panel that isn't up shows nothing.
 * - `path`: the row the latest open or re-target asked for, so follow mode never re-asks for
 *   the row a slow open is still pulling (a second ask would stop that pull and start over).
 */
const quickLookRequest: { opening: boolean; path: string | undefined } = { opening: false, path: undefined }

/** ⇧Space on `path`: optimistically open, so a second press right after reads the right state. */
export function beginQuickLookOpen(path: string): void {
  quickLookState.isOpen = true
  quickLookRequest.opening = true
  quickLookRequest.path = path
}

/** Whether nothing has shown since ⇧Space, so the next ask must open rather than re-target. */
export function isQuickLookOpening(): boolean {
  return quickLookState.isOpen && quickLookRequest.opening
}

/** Whether `path` is what the latest open or re-target asked for. */
export function isLatestQuickLookRequest(path: string): boolean {
  return quickLookRequest.path === path
}

/** Notes that follow mode asked for `path`. */
export function noteQuickLookRequest(path: string): void {
  quickLookRequest.path = path
}

/** The panel closed (or is closing): the next ⇧Space starts afresh. */
export function forgetQuickLookRequest(): void {
  quickLookRequest.opening = false
  quickLookRequest.path = undefined
}

/**
 * Settles what an open or re-target for `path` came to. `shown` ends the opening.
 * `superseded` changes nothing: the newer request (a cursor move, or a close) answers for the
 * panel. A file over the size limit says so in the one toast while the panel is open or
 * opening. A refusal while opening opened nothing and no close event follows, so it drops the
 * optimistic `isOpen` (a stale `true` would make the next ⇧Space "close" a panel that isn't
 * there); on a panel that's up, the backend shows the row's no-preview state instead.
 */
export function settleQuickLookOutcome(outcome: QuickLookOutcome, path: string): void {
  if (outcome.kind === 'shown') {
    quickLookRequest.opening = false
    return
  }
  if (outcome.kind === 'superseded') return
  if (outcome.kind === 'tooLarge' && quickLookState.isOpen) showQuickLookTooLarge(outcome.size, outcome.limit, path)
  if (isQuickLookOpening()) {
    quickLookState.isOpen = false
    forgetQuickLookRequest()
  }
}

/**
 * Close the panel because the focused pane went into an error state
 * (volume unmounted, listing failed, etc.). Sitting on a stale path while
 * the underlying volume is gone is worse than just dismissing the preview.
 *
 * Idempotent: no-op when already closed. Flips `isOpen` synchronously so any
 * subsequent dispatch sees the closed state, then fires the IPC. The
 * close-event observer in Rust will fire `quick-look-closed` once AppKit hides
 * the panel, but we don't depend on it: the synchronous flip is
 * what guarantees the next Shift+Space opens again instead of trying to
 * close-already-closed.
 */
function closeIfOpen(): boolean {
  if (!quickLookState.isOpen) return false
  quickLookState.isOpen = false
  forgetQuickLookRequest()
  void quickLookClose()
  return true
}

export function closeFromPaneError(): void {
  closeIfOpen()
}

/** Close from a main-window key (`shouldCloseFromMainWindowKey`). */
export function closeFromMainWindowKey(): boolean {
  return closeIfOpen()
}

/** Space with no modifier at all: the key Finder closes Quick Look with. */
function isPlainSpace(e: { code: string; shiftKey: boolean; metaKey: boolean; altKey: boolean; ctrlKey: boolean }) {
  return e.code === 'Space' && !e.shiftKey && !e.metaKey && !e.altKey && !e.ctrlKey
}

/**
 * Whether a main-window keydown closes an open Quick Look: plain Escape, or plain Space, which
 * closes like it does in Finder instead of toggling the selection behind the panel. The main
 * window sees these while the panel is still taking key focus, or after a click moved focus
 * back. A foreground dialog keeps both, and a text field keeps its Space.
 */
export function shouldCloseFromMainWindowKey(
  event: KeyboardEvent,
  dialogs: { dialogOpen: boolean; paletteOpen: boolean },
): boolean {
  if (!quickLookState.isOpen || dialogs.dialogOpen || dialogs.paletteOpen) return false
  if (event.key === 'Escape') return !event.metaKey && !event.ctrlKey && !event.altKey
  return isPlainSpace(event) && !isTextInputFocused()
}

/**
 * Whether this panel-forwarded keypress is the Quick Look gesture (⇧Space by
 * default). Resolved through the command registry, so it follows a rebind of
 * `file.quickLook` AND matches the whole combo: ⌥⇧Space and ⌘⇧Space are other
 * combos and must not dismiss the panel on their way elsewhere.
 *
 * The payload is a plain object from Rust, so we rebuild the `KeyboardEvent` the
 * matcher reads. `code === 'Space'` is the layout-independent fallback for the one
 * key whose `key` value is whitespace.
 */
function isQuickLookCloseKey(payload: QuickLookKeyEventPayload): boolean {
  const event = new KeyboardEvent('keydown', {
    key: payload.code === 'Space' ? ' ' : payload.key,
    code: payload.code,
    shiftKey: payload.shiftKey,
    metaKey: payload.metaKey,
    altKey: payload.altKey,
    ctrlKey: payload.ctrlKey,
  })
  return eventMatchesCommand(event, 'file.quickLook')
}

let attached = false

/**
 * Wire up the two Tauri event listeners. Idempotent — calling twice attaches
 * once. Pass a getter for the explorer ref (Svelte 5 component refs can be
 * `undefined` during construction, so we resolve lazily on each event).
 *
 * Returns an `UnlistenFn`-style cleanup that detaches both listeners.
 */
export async function initQuickLookListeners(
  getExplorer: () => ExplorerAPI | undefined,
  dispatchKeyboard: (commandId: 'file.quickLook') => Promise<void>,
): Promise<UnlistenFn> {
  if (attached) {
    // Belt and braces — the +page lifecycle should only call us once, but
    // returning a no-op keeps the API safe against double-attach during HMR.
    return () => {}
  }
  attached = true

  const unlistenClosed = await onQuickLookClosed(() => {
    quickLookState.isOpen = false
    forgetQuickLookRequest()
  })

  const unlistenKey = await onQuickLookKey((payload) => {
    // The Quick Look key toggles through the dispatch core like any keypress, so
    // the central keyboard+menu dedup drops the File menu's late duplicate of
    // the same press instead of letting it reopen the panel. The native monitor
    // consumes ⇧Space before it gets here, so this is the path for a rebound
    // Quick Look key.
    if (isQuickLookCloseKey(payload)) {
      void dispatchKeyboard('file.quickLook')
      return
    }
    // Plain Space closes like it does in Finder. It reaches us only if the panel
    // forwards it anyway (the native monitor wasn't installed), and must never
    // reach the pane, where it would toggle the selection.
    if (isPlainSpace(payload)) {
      closeIfOpen()
      return
    }
    // Everything else flows through the focused pane's existing navigation
    // primitives. The explorer ref encodes "which pane is focused" and "which
    // primitive handles ArrowDown vs PageUp"; we keep this listener narrow.
    const explorer = getExplorer()
    explorer?.routePanelKey(payload)
  })

  return () => {
    attached = false
    unlistenClosed()
    unlistenKey()
  }
}
