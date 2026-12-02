/**
 * The "too big for Quick Look" toast: a file inside an archive over the Quick Look size
 * limit (`advanced.quickLookSizeLimitMb`), which the backend refuses before copying it out.
 *
 * One toast at a time: every refusal re-adds under the same id, so cursoring through a
 * folder of big entries replaces the toast in place (fresh text, fresh clock) and never
 * stacks a pile. It hides by itself after seven seconds.
 */

import { addToast } from '#lib/ui/toast/index.js'
import { formatByteSize } from '#lib/units/index.js'
import { formatRoundSize } from '#lib/units/byte-size.js'

import QuickLookTooLargeToastContent from './QuickLookTooLargeToastContent.svelte'

export const QUICK_LOOK_TOO_LARGE_TOAST_ID = 'quick-look-too-large'

const QUICK_LOOK_TOO_LARGE_TOAST_MS = 7000

/**
 * Says the file (`size` bytes) is over the limit (`limit` bytes). The size follows the
 * person's size format; the limit reads in decimal units, as its "(MB)" setting is set.
 */
export function showQuickLookTooLarge(size: number, limit: number): void {
  addToast(QuickLookTooLargeToastContent, {
    id: QUICK_LOOK_TOO_LARGE_TOAST_ID,
    level: 'info',
    dismissal: 'transient',
    timeoutMs: QUICK_LOOK_TOO_LARGE_TOAST_MS,
    props: { sizeText: formatByteSize(size), limitText: formatRoundSize(limit, 'si') },
  })
}
