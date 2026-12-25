/**
 * Opens the tag editor (⌃T, or "Tags…" in the right-click menu) on the focused pane's
 * selection, else its cursor row, hung off the cursor row. Only where a tag can be stored
 * there (`rowCanHoldTags`: a volume with extended attributes, a real entry on it), the same
 * gate the menu's color circles pass; elsewhere it does nothing, as the greyed menu row says.
 *
 * The popover reads what the paths carry itself (`get_tags_on_selection`); this reads the
 * press's paths once, which its apply writes to.
 */

import { getSelectionSnapshot } from '#lib/tauri-commands/index.js'
import { getAppLogger } from '#lib/logging/logger.js'
import { lastName } from '#lib/path/grammar.js'
import { readPressedRows } from '../pane/listing/pressed-rows'
import { rowCanHoldTags } from '../pane/volume/row-capabilities'
import type { createDialogState } from '../pane/dialogs/dialog-state.svelte'
import type { PaneAccess } from '../pane/pane-access'
import type { PendingPressKeys, WaitingPress } from '../pane/file-operations/pending-press-keys'

const log = getAppLogger('fileExplorer')

type DialogState = ReturnType<typeof createDialogState>

export async function openTagEditor(
  access: PaneAccess,
  dialogs: DialogState,
  pendingPressKeys: PendingPressKeys,
): Promise<void> {
  await pendingPressKeys.run({ byPerson: true }, (waiting) => showTagEditor(access, dialogs, waiting))
}

/** Answers whether the editor opened. */
async function showTagEditor(access: PaneAccess, dialogs: DialogState, waiting: WaitingPress): Promise<boolean> {
  const side = access.getFocusedPane()
  const paneRef = access.getPaneRef(side)
  const listingId = paneRef?.getListingId()
  const volumeId = access.getPaneVolumeId(side)
  const folderPath = access.getPanePath(side)
  if (!paneRef || !listingId || !rowCanHoldTags(volumeId, folderPath)) return false
  const includeHidden = access.getShowHiddenFiles()
  let pressed
  try {
    pressed = await readPressedRows(
      paneRef,
      async ({ backendRows, expectedSequence }) =>
        (await getSelectionSnapshot(listingId, includeHidden, backendRows, expectedSequence)).paths,
      { cursorFallback: true, isCalledOff: waiting.isCalledOff },
    )
  } catch (error) {
    log.warn('openTagEditor: reading the selection threw, bailing. error={error}', { error })
    return false
  }
  if (pressed.kind !== 'read' || pressed.value.length === 0) return false
  const paths = pressed.value
  const anchor = paneRef.getCursorRowElement()
  if (!anchor || !waiting.goOn()) return false
  dialogs.showTagEditor({
    anchor,
    listingId,
    paths,
    itemName: paths.length === 1 ? lastName(paths[0]) : null,
    volumeId,
    folderPath,
    sourcePaneSide: side,
  })
  return true
}
