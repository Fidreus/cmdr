/**
 * The Change attributes dialog's words for "nothing here can change": the selection's own reason
 * (its filesystem, every item a link) or why the read gave no overview. Pure, so each answer's
 * sentence is pinned by a test.
 */

import { tString } from '#lib/intl/messages.svelte.js'
import { formatInteger } from '#lib/intl/number-format.js'
import type { AttributesUnavailable } from '#lib/ipc/bindings.js'
import type { MessageKey } from '#lib/intl/keys.gen.js'
import type { OverviewAnswer } from './overview-read'

const UNAVAILABLE: Record<AttributesUnavailable, MessageKey> = {
  noPermissionsOnThisFilesystem: 'fileOperations.attributes.unavailable.noPermissionsOnThisFilesystem',
  throughOsMount: 'fileOperations.attributes.unavailable.throughOsMount',
  readOnlyVolume: 'fileOperations.attributes.unavailable.readOnlyVolume',
  unknownFilesystem: 'fileOperations.attributes.unavailable.unknownFilesystem',
  notSupportedHere: 'fileOperations.attributes.unavailable.notSupportedHere',
}

/**
 * Why the dialog offers nothing to change, worded, or `null` when it has controls to show. A
 * cancelled read can't reach a person (the dialog closed first); it words as the generic one.
 */
export function messageOfAnswer(answer: OverviewAnswer): string | null {
  switch (answer.kind) {
    case 'read': {
      const a = answer.overview.attributes
      if (a.unavailable !== null) return tString(UNAVAILABLE[a.unavailable])
      if (a.files + a.folders > 0) return null
      if (a.links > 0 && a.unreadable === 0) return tString('fileOperations.attributes.onlyLinks')
      return tString('fileOperations.attributes.unreadable', {
        countText: formatInteger(a.unreadable),
        count: a.unreadable,
      })
    }
    case 'failed':
      switch (answer.failure.type) {
        case 'timedOut':
          return tString('fileOperations.attributes.failed.timedOut')
        case 'volumeGone':
          return tString('fileOperations.attributes.failed.volumeGone')
        case 'cancelled':
        case 'internal':
          return tString('fileOperations.attributes.failed.internal')
      }
      break
    case 'unsettled':
      return tString('fileOperations.attributes.failed.unsettled')
    case 'nothing':
      return tString('fileOperations.attributes.failed.nothing')
  }
  return null
}
