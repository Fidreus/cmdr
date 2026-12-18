/**
 * The warning toast beside a trash that took some items and had to leave the rest
 * (`composeTrashRefusedToast`'s sentence). One raise for the window that started the
 * trash and for one that adopted it (Show on its queue row), so both offer the same
 * way through: with `askFinder`, "Ask Finder to delete" (`ask-finder.ts`,
 * cmdr-reports#164), persistent since it carries a choice; without, plain text.
 */

import { addToast } from '#lib/ui/toast/index.js'
import TrashRefusedToastContent from './TrashRefusedToastContent.svelte'

export function raiseTrashRefusedToast(message: string, askFinder: (() => void) | null): void {
  if (askFinder !== null) {
    addToast(TrashRefusedToastContent, {
      level: 'warn',
      dismissal: 'persistent',
      props: { message, onAsk: askFinder },
    })
    return
  }
  // 10 s to match the trash toast it stands beside.
  addToast(message, { level: 'warn', timeoutMs: 10000 })
}
