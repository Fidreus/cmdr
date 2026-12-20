/**
 * The "Loading metadata…" sub-state of a RE-SORT: picking the Tags sort on a listing whose tags
 * aren't all read yet makes the backend hold `resortListing` until they settle (the pane never shows
 * rows in an unsettled tag order). The pane keeps its old rows, paint-only, under the same loading
 * cover a first load uses, fed by the `listing-progress` events (`readingTags`) the backend sends
 * for that listing meanwhile.
 *
 * The hold belongs to ONE request: `begin` returns its token, and only that token's `end` releases
 * it, so the held call finishing late (it ends `superseded` once a newer sort replaced it) never
 * clears a newer hold. The cover waits out the same grace period as a load
 * (`LISTING_LOADING_DELAY_MS`), so a re-sort of an already settled listing, which answers at once,
 * never flashes it. `cancel` runs the cancel the pane registered at `begin`; Escape is wired to it.
 */

import type { ListingPhase, ListingProgressEvent } from '#lib/ipc/bindings.js'
import { LISTING_LOADING_DELAY_MS } from '../listing/listing-presentation.svelte'

export interface SortHoldDeps {
  /** Hears every `listing-progress` event; resolves to the unsubscribe (`onListingProgress`). */
  subscribe: (listener: (event: ListingProgressEvent) => void) => Promise<() => void>
}

export interface SortHold {
  /** A re-sort is waiting on the backend for tags (shown or not). */
  readonly active: boolean
  /** The hold has outlasted the grace period: the loading cover is up. */
  readonly visible: boolean
  /** Where the tag reading is, for the cover; zeroed (total 0) until the first event arrives. */
  readonly phase: ListingPhase | null
  /** Starts a hold for `listingId`. `onCancel` is what Escape runs. Returns the hold's token. */
  begin(listingId: string, onCancel: () => void): number
  /** Releases the hold `token` started; a stale token (a newer hold took over) does nothing. */
  end(token: number): void
  /** Releases whatever hold is active, whoever's it is (a new sort replaces it). */
  release(): void
  /** Escape: runs the active hold's cancel. Returns whether a hold was active. */
  cancel(): boolean
}

export function createSortHold(deps: SortHoldDeps): SortHold {
  let active = $state(false)
  let visible = $state(false)
  let phase = $state<ListingPhase | null>(null)
  let currentToken = 0
  let cancelHandler: (() => void) | null = null
  let graceTimer: ReturnType<typeof setTimeout> | undefined
  let unsubscribe: (() => void) | null = null

  function stop(): void {
    active = false
    visible = false
    phase = null
    cancelHandler = null
    clearTimeout(graceTimer)
    graceTimer = undefined
    unsubscribe?.()
    unsubscribe = null
  }

  return {
    get active() {
      return active
    },
    get visible() {
      return visible
    },
    get phase() {
      return phase
    },
    begin(listingId, onCancel) {
      stop()
      const token = ++currentToken
      active = true
      phase = { kind: 'readingTags', done: 0, total: 0 }
      cancelHandler = onCancel
      graceTimer = setTimeout(() => {
        visible = true
      }, LISTING_LOADING_DELAY_MS)
      void deps
        .subscribe((event) => {
          if (token !== currentToken || event.listingId !== listingId) return
          if (event.phase?.kind === 'readingTags') phase = event.phase
        })
        .then((unlisten) => {
          // The hold ended (or was replaced) before the subscription landed: drop it again.
          if (token === currentToken && active) unsubscribe = unlisten
          else unlisten()
        })
      return token
    },
    end(token) {
      if (token === currentToken) stop()
    },
    release() {
      stop()
    },
    cancel() {
      if (!active) return false
      const handler = cancelHandler
      handler?.()
      return true
    },
  }
}
