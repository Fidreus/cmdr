/**
 * The three ways out of the F-keys offer, and what each one records.
 *
 * Separate from `function-keys-nudge.ts` so the toast body can reach the
 * answers without importing the module that mounts it (`import-cycles`). Every
 * exit lands on a `function_keys_answered`, and the toast frame's × reports
 * `dismissed` rather than `no`, the same split the other offers keep.
 */

import { addToast, dismissToast } from '#lib/ui/toast/index.js'
import { trackEvent } from '#lib/tauri-commands/index.js'
import { setSetting } from '#lib/settings/index.js'
import { tString } from '#lib/intl/messages.svelte.js'

/** How the offer ended. `dismissed` is the toast frame's ×, ❌ never an active refusal. */
export type FunctionKeysAnswer = 'yes' | 'no' | 'dismissed'

/** Records how the offer ended. The one place `function_keys_answered` is sent. */
export function recordFunctionKeysAnswer(answer: FunctionKeysAnswer): void {
  void trackEvent('function_keys_answered', { answer })
}

/** "No, thanks": retire the toast and never ask again. The setting stays off. */
export function declineFunctionKeys(toastId: string): void {
  dismissToast(toastId)
  recordFunctionKeysAnswer('no')
}

/**
 * "Yes, use F-keys": turn the setting on. The applier pushes it to the backend,
 * which flips the keys at once, since Cmdr is in front while the person clicks.
 */
export function acceptFunctionKeys(toastId: string): void {
  dismissToast(toastId)
  recordFunctionKeysAnswer('yes')
  setSetting('keyboard.standardFunctionKeys', true)
  addToast(tString('main.functionKeysNudge.accepted'), { level: 'success' })
}
