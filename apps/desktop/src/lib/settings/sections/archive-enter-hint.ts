/**
 * Which escape-key hint an archive Enter row shows under its description: the key that does what
 * the row's setting doesn't (Open in default app under Browse, Browse inside under Open), or both
 * under Ask. Pure: the caller reads the live setting and which commands have a key right now.
 *
 * A hint names only a key that runs its command, so a removed binding drops its half, and with
 * no key left the row shows no hint at all.
 */

import type { EnterAction } from '#lib/file-explorer/pane/opening/archive-enter-policy.js'

/** The hint message to show: one key, the other, both, or none. */
export type ArchiveEnterHint = 'openInstead' | 'browseInstead' | 'both' | null

export function archiveEnterHint(
  action: EnterAction,
  bound: { openInDefaultApp: boolean; browseInside: boolean },
): ArchiveEnterHint {
  const open = bound.openInDefaultApp ? 'openInstead' : null
  const browse = bound.browseInside ? 'browseInstead' : null
  if (action === 'browse') return open
  if (action === 'open') return browse
  return open && browse ? 'both' : (open ?? browse)
}
