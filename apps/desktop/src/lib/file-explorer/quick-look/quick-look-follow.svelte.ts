/**
 * Quick Look cursor-follow: while the Quick Look panel is open, push the path
 * under the focused pane's cursor to the backend on every cursor move, pane
 * switch, or navigation — plus a companion effect that dismisses the panel when
 * the focused pane drops into an error state. Lifted out of `DualPaneExplorer`
 * into a `*.svelte.ts` factory owning both reactive `$effect`s and its debounce
 * timer.
 *
 * Created synchronously during component init (the `initListingDiffSync` pattern)
 * so the effects get Svelte's tracking context; `cleanup()` clears the pending
 * timer from `onDestroy`.
 */

import { quickLookOpen, quickLookSetPath } from '#lib/tauri-commands/index.js'
import {
  closeFromPaneError,
  isLatestQuickLookRequest,
  isQuickLookOpening,
  noteQuickLookRequest,
  quickLookState,
  settleQuickLookOutcome,
} from '#lib/file-explorer/quick-look/quick-look-state.svelte.js'
import { getAppLogger } from '#lib/logging/logger.js'
import { rowIsOnPhoneOrServer } from '../pane/volume/volume-capabilities'
import type { FilePaneAPI } from '../pane/types'

const log = getAppLogger('fileExplorer')

const QUICK_LOOK_FOLLOW_DEBOUNCE_MS = 100

/**
 * A file on a phone or a server macOS doesn't mount waits longer before we ask, so
 * stepping through a phone's photos doesn't start a pull per file. The backend stops a
 * pull the next request overtakes, but only between transfer windows, and an MTP window
 * is up to 8 MiB: a pull started on the way costs that much before it stops.
 *
 * A file inside an archive keeps the quick pace: a superseded zip pull stops within one
 * 128 KiB chunk, and key repeat (~83 ms at macOS's default rate) beats 100 ms, so a held
 * arrow still pulls nothing on the way.
 */
const QUICK_LOOK_FOLLOW_REMOTE_DEBOUNCE_MS = 300

export interface QuickLookFollowDeps {
  getFocusedPane: () => 'left' | 'right'
  getPaneRef: (pane: 'left' | 'right') => FilePaneAPI | undefined
  getPaneVolumeId: (pane: 'left' | 'right') => string
}

export interface QuickLookFollow {
  /** Clears any pending debounce timer. Call from `onDestroy`. */
  cleanup: () => void
}

export function initQuickLookFollow(deps: QuickLookFollowDeps): QuickLookFollow {
  // The generation counter (same pattern as `type-to-jump-state.svelte.ts`)
  // drops out-of-order responses if the user nav-bursts faster than IPC round-trip;
  // each scheduled call captures its generation and bails on a stale fire.
  let quickLookFollowGeneration = 0
  let quickLookFollowTimer: ReturnType<typeof setTimeout> | null = null

  // Quick Look cursor-follow: while the panel is open, push the path under the
  // focused pane's cursor to the backend on every cursor move, pane switch, or
  // directory navigation. The backend copies a file with no file of its own on this Mac
  // (inside an archive, on a phone or server) out to a temp first, so no skip logic is
  // needed here.
  //
  // Trailing-edge debounce ~100 ms (300 ms on a phone or server): holding ArrowDown
  // shouldn't fire `reloadData` 60×/s, nor pull every file it passes.
  $effect(() => {
    if (!quickLookState.isOpen) {
      // Panel closed → cancel any pending dispatch. Every close path forgets the last
      // request (`forgetQuickLookRequest`), so re-opening on the same entry isn't deduped.
      if (quickLookFollowTimer !== null) {
        clearTimeout(quickLookFollowTimer)
        quickLookFollowTimer = null
      }
      return
    }
    const pane = deps.getFocusedPane()
    const paneRef = deps.getPaneRef(pane)
    const path = paneRef?.getPathUnderCursor()
    const volId = deps.getPaneVolumeId(pane)
    // Bail when the pane isn't ready or the cursor isn't on a resolvable entry.
    // No path → don't reloadData with stale state; wait for the next $effect fire
    // once the entry resolves (FilePane fetches it on every cursorIndex change).
    if (!path || !volId) return
    // Only a row on a volume macOS doesn't mount waits longer; an archive entry doesn't.
    const debounceMs = rowIsOnPhoneOrServer(volId, path)
      ? QUICK_LOOK_FOLLOW_REMOTE_DEBOUNCE_MS
      : QUICK_LOOK_FOLLOW_DEBOUNCE_MS
    const generation = ++quickLookFollowGeneration
    if (quickLookFollowTimer !== null) clearTimeout(quickLookFollowTimer)
    quickLookFollowTimer = setTimeout(() => {
      quickLookFollowTimer = null
      // Stale-generation check: a newer cursor move bumped the generation
      // while this timer was waiting. Drop this fire — the newer one will
      // schedule its own.
      if (generation !== quickLookFollowGeneration) return
      // Panel could have closed during the debounce window. Skip the IPC.
      if (!quickLookState.isOpen) return
      // Skip if the path hasn't changed since the last ask (this one's, or the ⇧Space
      // open's): a focused-pane setCursorIndex during nav can fire the $effect with the same
      // entry resolved, and the panel opening fires it on the row the open is already
      // pulling. Asking again would stop that pull and start it over.
      if (isLatestQuickLookRequest(path)) return
      noteQuickLookRequest(path)
      // While the first open is still copying out, nothing is on screen to re-target, so the
      // open follows the cursor: it opens on the row the cursor rests on. The new request's
      // ticket stops the old pull, which answers `superseded`.
      const ask = isQuickLookOpening() ? quickLookOpen : quickLookSetPath
      ask(path, volId)
        .then((outcome) => {
          // On a refusal the backend shows the row's no-preview state (or, while opening,
          // opens nothing); the one toast says why, replaced in place however many big
          // entries the cursor passes.
          settleQuickLookOutcome(outcome, path)
        })
        .catch((e: unknown) => {
          log.warn('Quick Look follow failed: {error}', { error: e })
        })
    }, debounceMs)
  })

  // Quick Look error-state close: when the focused pane transitions into
  // an error state (volume unmounted, listing failed) while the panel is open,
  // dismiss the panel. Sitting on a stale path while the underlying volume is
  // gone is worse UX than just closing — and the cursor-follow effect above
  // would otherwise be stuck on the last-known path until the user moves
  // focus or navigates somewhere reachable.
  $effect(() => {
    if (!quickLookState.isOpen) return
    const paneRef = deps.getPaneRef(deps.getFocusedPane())
    // `getErrorState` reads two `$state` fields under the hood
    // (`friendlyError`, `unreachable`), so Svelte tracks them through this
    // call and we re-run when either flips. Don't bother destructuring —
    // the call site is the dependency.
    if (paneRef?.getErrorState()) {
      closeFromPaneError()
    }
  })

  return {
    cleanup: () => {
      if (quickLookFollowTimer !== null) clearTimeout(quickLookFollowTimer)
    },
  }
}
