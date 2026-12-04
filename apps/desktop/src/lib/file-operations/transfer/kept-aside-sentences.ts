/**
 * The sentences an `originals_kept_aside` failure opens with: where the user's
 * originals are, and what happens to them next. The caller appends the cause's
 * own message and suggestion.
 *
 * The typed `reason` on each original picks the set (❌ never the cause's words):
 * a folder that took the name needs the person to rename it back, while a replace
 * the share interrupted is put back by Cmdr's own sweep (the in-flight ledger, on
 * the share's next arrival, a listing of its folder, or the next launch). A mixed
 * list takes the folder set, whose advice (rename them back) is safe for both.
 */

import type { RecoveredOriginal } from '#lib/file-explorer/types.js'
import { escapeHtml } from '#lib/tooltip/tooltip.js'
import { w } from './transfer-error-catalog'

export interface KeptAsideSentences {
  /** Where the originals are, opening the message. */
  moved: string
  /** What happens next, opening the suggestion. */
  next: string
}

/** Picks the sentence set by the originals' typed reasons. */
export function keptAsideSentences(recovered: RecoveredOriginal[]): KeptAsideSentences {
  return recovered.every((original) => original.reason === 'replaceInterrupted')
    ? replaceInterruptedSentences(recovered)
    : folderTookNameSentences(recovered)
}

/** Where each original went and what to do next, for a folder that took its name. */
function folderTookNameSentences(recovered: RecoveredOriginal[]): KeptAsideSentences {
  const one = recovered.length === 1 ? recovered[0] : undefined
  return one
    ? {
        moved: w('originalsKeptAside.message.one', { path: escapeHtml(one.path), keptAt: escapeHtml(one.keptAt) }),
        next: w('originalsKeptAside.suggestion.one', { keptAt: escapeHtml(one.keptAt) }),
      }
    : {
        moved: w('originalsKeptAside.message.many', { count: recovered.length }),
        next: w('originalsKeptAside.suggestion.many'),
      }
}

/** Where each original waits and that Cmdr puts it back, for a replace the share interrupted. */
function replaceInterruptedSentences(recovered: RecoveredOriginal[]): KeptAsideSentences {
  const one = recovered.length === 1 ? recovered[0] : undefined
  return one
    ? {
        moved: w('originalsKeptAside.replaceInterrupted.message.one', {
          path: escapeHtml(one.path),
          keptAt: escapeHtml(one.keptAt),
        }),
        next: w('originalsKeptAside.replaceInterrupted.suggestion.one', { keptAt: escapeHtml(one.keptAt) }),
      }
    : {
        moved: w('originalsKeptAside.replaceInterrupted.message.many', { count: recovered.length }),
        next: w('originalsKeptAside.replaceInterrupted.suggestion.many'),
      }
}
