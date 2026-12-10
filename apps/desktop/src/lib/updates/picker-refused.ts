/**
 * A native picker that answered nothing was either cancelled or never shown: after a silent update
 * replaced the app bundle, macOS can refuse to make its panel (CRASH-466RV), and the picker then
 * silently doesn't appear. The backend tells the two apart (`src-tauri/src/native_picker.rs`); this
 * says a restart fixes the second.
 *
 * Every picker call site calls `noticeIfPickerRefused()` right after an empty answer, or the
 * refusal would be told at the next real cancel instead.
 */

import { takeEmptyPickReason } from '#lib/tauri-commands/index.js'
import { addToast } from '#lib/ui/toast/index.js'
import { getAppLogger } from '#lib/logging/logger.js'
import PickerRefusedToastContent from './PickerRefusedToastContent.svelte'

const log = getAppLogger('updater')

/** One toast however many pickers were refused: each new one replaces it in place. */
const PICKER_REFUSED_TOAST_ID = 'picker-refused'

/** Shows the restart toast in this window. */
export function showPickerRefusedToast(): void {
  addToast(PickerRefusedToastContent, { id: PICKER_REFUSED_TOAST_ID, level: 'warn', dismissal: 'persistent' })
}

/** Asks why the picker this window just opened answered nothing, and raises the toast when macOS refused it. */
export async function noticeIfPickerRefused(): Promise<void> {
  let reason
  try {
    reason = await takeEmptyPickReason()
  } catch (error) {
    // A picker's cancel needs no answer, so a broken bridge leaves it at that.
    log.warn('Couldn’t ask why the picker answered nothing: {error}', { error })
    return
  }
  if (reason === 'panel_refused') {
    log.warn('macOS didn’t show the picker; a restart onto the installed update fixes it')
    showPickerRefusedToast()
  }
}
