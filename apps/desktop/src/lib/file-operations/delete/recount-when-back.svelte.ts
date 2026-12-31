/**
 * Counts the delete dialog's selection again once its server is back.
 *
 * A dialog opened while the server was away says its items couldn't be counted. The pane behind it
 * reconnects by itself, so the count has to follow, or the person decides on a size nobody knows.
 *
 * ❗ Once per live spell, like the pane's own `createLiveRetry`
 * (`../../file-explorer/pane/connect/live-retry.svelte.ts`): a count that stops while the server
 * answers all along has another reason, and counting again would be a loop. A spell counts as new
 * when it began after that walk did, so a server that left and came back mid-walk heals too.
 *
 * Only volumes with a session of their own. A drive's walk decides trash or delete for online-only
 * files, and a confirm waits for its FIRST answer alone (`awaitOnlineOnlyAnswer`).
 */

import { untrack } from 'svelte'
import { isLiveSession } from '#lib/file-explorer/navigation/connection-state.js'
import { getAppLogger } from '#lib/logging/logger.js'
import { getVolumes } from '#lib/stores/volume-store.svelte.js'
import type { CountStopped } from './delete-scan-state.svelte'

const log = getAppLogger('deleteDialog')

export interface RecountDeps {
  /** The items' volume. */
  getVolumeId: () => string
  scan: { readonly countStopped: CountStopped | null; recount: () => void }
  /** Whether a confirm is on its way: it names the walk it saw, so no new one may take its place. */
  getConfirming: () => boolean
}

/** Call it before the first walk starts, while the component initializes. */
export function recountWhenBack(deps: RecountDeps): void {
  /** The live spell the last walk belongs to, `null` for one that began with the server away. */
  let walkedIn = spellOf(deps.getVolumeId())

  $effect(() => {
    const spell = spellOf(deps.getVolumeId())
    // Away: whatever comes next is a new spell, also when it's live the same way as before.
    if (spell === null) walkedIn = null
    if (deps.scan.countStopped === null || deps.getConfirming()) return
    if (spell === null || spell === walkedIn) return
    walkedIn = spell
    log.info('The volume is back, so the items are counted again')
    untrack(() => {
      deps.scan.recount()
    })
  })
}

/** How the volume is live, as the volume list has it now, or `null` while it isn't. */
function spellOf(volumeId: string): string | null {
  const info = getVolumes().find((volume) => volume.id === volumeId)
  return info && isLiveSession(info.connectionState) ? `${info.path}:${info.connectionState ?? ''}` : null
}
