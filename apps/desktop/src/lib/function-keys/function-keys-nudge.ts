/**
 * Raising the "use F1, F2, and the rest as F-keys in Cmdr?" offer.
 *
 * Once-ever, and the ledger is stamped the moment the toast goes UP: a crash
 * between raising and answering costs one offer, where stamping on the answer
 * would risk repeating the toast forever.
 *
 * Whether to call this at all is `should-show-function-keys-nudge.ts`; what
 * the answers do is `function-keys-nudge-answer.ts`.
 */

import { addToast } from '#lib/ui/toast/index.js'
import { markNudgeOffered } from '#lib/nudges/nudge-store.js'
import { trackEvent } from '#lib/tauri-commands/index.js'
import { recordFunctionKeysAnswer } from './function-keys-nudge-answer'
import FunctionKeysNudgeToastContent from './FunctionKeysNudgeToastContent.svelte'

/** Dedup id of the offer toast, so a second raise can never stack two. */
export const FUNCTION_KEYS_NUDGE_TOAST_ID = 'function-keys-nudge'

/**
 * Raises the offer and stamps the nudge ledger on the way up. Persistent: it's
 * asked once in the life of an install, so it waits to be read.
 */
export function offerStandardFunctionKeys(): void {
  markNudgeOffered('fKeyMode')
  void trackEvent('function_keys_offered')
  addToast(FunctionKeysNudgeToastContent, {
    level: 'info',
    dismissal: 'persistent',
    id: FUNCTION_KEYS_NUDGE_TOAST_ID,
    // Fires only on the frame's ×, never on the buttons' own `dismissToast`.
    onDismiss: () => {
      recordFunctionKeysAnswer('dismissed')
    },
  })
}
