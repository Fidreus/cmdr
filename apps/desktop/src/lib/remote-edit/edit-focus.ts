/**
 * Where the keyboard goes when this feature's list or a question of its closes: back to the list the question
 * came from, else to the pane. ❌ Never to `<body>`, where the arrows do nothing.
 */

import { focusHome, isFocusAdrift } from '#lib/ui/focus-restore.js'
import { editById, openRemoteEditList, remoteEditState } from './remote-edit-state.svelte'

/** A question is over. The operation log, which can ask one too, has its focus back from the dialog itself. */
export function afterQuestion(): void {
  const from = remoteEditState.askedFrom
  remoteEditState.askedFrom = null
  if (from !== null && editById(from)?.listed === true) openRemoteEditList(from)
  else if (isFocusAdrift()) focusHome()
}

/** The list closed. `corner`: its button, which the popover gives the focus to and which answers no pane key. */
export function afterList(corner: HTMLElement | undefined): void {
  if (remoteEditState.listOpen || remoteEditState.dialog !== null || remoteEditState.putBack !== null) return
  if (isFocusAdrift() || (corner !== undefined && document.activeElement === corner)) focusHome()
}
