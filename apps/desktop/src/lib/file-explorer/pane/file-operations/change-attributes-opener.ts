/**
 * Opens the Change attributes dialog over the focused pane's selection, else its cursor row.
 * The dialog reads what it shows itself (`overviewReadForPress`, Rust's aggregate); this reads
 * the same press's paths once, which the confirm starts the operation on. A folder where
 * nothing can change still opens it: the dialog says why (its read's reason). Only the
 * search-results snapshot, which has no listing to read, says so in an alert instead.
 */

import { getDeleteSelection } from '#lib/tauri-commands/index.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { getAppLogger } from '#lib/logging/logger.js'
import { overviewReadForPress } from '#lib/file-operations/attributes/overview-read.js'
import { capabilitiesForPane } from '../volume/volume-capabilities'
import { operationStartIsBlocked } from './operation-start-gate'
import { readPressedRows, type PressedRows } from '../listing/pressed-rows'
import type { createDialogState } from '../dialogs/dialog-state.svelte'
import type { PaneAccess } from '../pane-access'

const log = getAppLogger('fileExplorer')

type DialogState = ReturnType<typeof createDialogState>

export async function openChangeAttributesDialog(access: PaneAccess, dialogs: DialogState): Promise<void> {
  if (operationStartIsBlocked()) return
  const sourcePane = access.getFocusedPane()
  const sourcePaneRef = access.getPaneRef(sourcePane)
  const sourceVolumeId = access.getPaneVolumeId(sourcePane)
  const sourceFolderPath = access.getPanePath(sourcePane)
  if (!capabilitiesForPane(sourceVolumeId, sourceFolderPath).hasBackendListing) {
    dialogs.showAlert(
      tString('fileOperations.attributes.title'),
      tString('fileOperations.attributes.unavailable.notSupportedHere'),
    )
    return
  }
  const listingId = sourcePaneRef?.getListingId()
  if (!sourcePaneRef || !listingId) return
  const includeHidden = access.getShowHiddenFiles()
  let pressed
  try {
    // Paths and counts only: no entry is shown here, so no preview is read.
    pressed = await readPressedRows(
      sourcePaneRef,
      ({ backendRows, expectedSequence }: PressedRows) =>
        getDeleteSelection(listingId, includeHidden, backendRows, expectedSequence, 0),
      { cursorFallback: true },
    )
  } catch (error) {
    log.warn('openChangeAttributesDialog: reading the selection threw, bailing. error={error}', { error })
    return
  }
  if (pressed.kind !== 'read' || pressed.value.paths.length === 0) return
  const { paths, fileCount, folderCount } = pressed.value
  dialogs.showChangeAttributes({
    sourcePaneSide: sourcePane,
    read: overviewReadForPress(sourcePaneRef, sourceVolumeId, includeHidden),
    sourcePaths: paths,
    sourceFolderPath,
    sourceVolumeId,
    fileCount,
    folderCount,
    initiator: 'user',
  })
}
