/**
 * "Checking your phone…" while ⌘V's clipboard read asks a phone which of the cut files are still on it
 * (the last move of them stopped as the phone went away, so nobody knows). That can take ten seconds,
 * and nothing else on screen moves. Only the backend knows a phone is asked: it sends
 * `paste-checks-phone` (`apps/desktop/src-tauri/src/clipboard/DETAILS.md` § "What a stopped move
 * leaves"). ❌ Never for this computer's own files: a pulled USB stick is asked nothing.
 *
 * ⚠️ **Main window only**, like the paste: `routes/(main)/window-services.ts`.
 */

import type { UnlistenFn } from '@tauri-apps/api/event'
import { tString } from '#lib/intl/messages.svelte.js'
import { onPasteChecksPhone } from '#lib/tauri-commands/index.js'
import { addToastForPane, dismissToast, type ToastOriginPane } from '#lib/ui/toast/index.js'

/** A phone that answers sooner than this gets no words: they'd only flash. */
export const PHONE_CHECK_TOAST_DELAY_MS = 400

/** The read that's running: what to do once its phone is asked. One at a time, since a paste is a press. */
let onAsked: (() => void) | null = null

export function startPhoneCheckListener(): Promise<UnlistenFn> {
  return onPasteChecksPhone(() => onAsked?.())
}

/** Runs the clipboard `read` of a paste into `pane`, saying so while it waits for a phone. */
export async function sayingWhilePhoneIsChecked<T>(pane: ToastOriginPane, read: () => Promise<T>): Promise<T> {
  const id = `paste-checks-phone-${pane}`
  let timer: ReturnType<typeof setTimeout> | undefined
  const say = () => {
    timer ??= setTimeout(() => {
      addToastForPane(pane, tString('fileExplorer.clipboard.checkingPhone'), {
        level: 'info',
        dismissal: 'persistent',
        id,
      })
    }, PHONE_CHECK_TOAST_DELAY_MS)
  }
  onAsked = say
  try {
    return await read()
  } finally {
    if (onAsked === say) onAsked = null
    if (timer !== undefined) {
      clearTimeout(timer)
      dismissToast(id)
    }
  }
}
