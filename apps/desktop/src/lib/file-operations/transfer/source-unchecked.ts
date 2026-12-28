/**
 * What a copy out of a disk image says when nobody could compare the image with its own
 * checksums: it's on a server or a phone, where that would download all of it, or it has none.
 */

import { tString } from '#lib/intl/messages.svelte.js'

/** The one sentence, or nothing when the image was checked (or it wasn't a disk image). */
export function sourceUncheckedSentences(sourceUnchecked: boolean | undefined): string[] {
  return sourceUnchecked ? [tString('transfer.sourceUnchecked')] : []
}
