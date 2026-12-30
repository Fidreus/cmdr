/**
 * Keeps an element at least as tall as it was while something in it is being worked out again.
 *
 * The copy dialog's filter drops the counts and the clash choices on every change and brings them
 * back a moment later. The dialog shrank and grew with them, and since a shrunk dialog goes back to
 * the spot it opened at (`#lib/ui/modal-anchor.ts`), the field being typed in hopped down and up at
 * every pause.
 */

import type { Attachment } from 'svelte/attachments'

/** Holds the height from the moment `getStarts` says so, until neither getter does. */
export function holdHeight({
  getStarts,
  getGoesOn,
}: {
  getStarts: () => boolean
  getGoesOn: () => boolean
}): Attachment<HTMLElement> {
  return (node) => {
    let held = false
    // `pre`: the height is read before the change that starts the hold takes anything away.
    $effect.pre(() => {
      const starts = getStarts()
      const goesOn = getGoesOn()
      if (held === (starts || (held && goesOn))) return
      held = !held
      node.style.minHeight = held ? `${String(node.offsetHeight)}px` : ''
    })
  }
}
