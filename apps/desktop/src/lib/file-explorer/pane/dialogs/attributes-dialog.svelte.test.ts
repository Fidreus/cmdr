/**
 * The Change attributes dialog's slot: it holds what it opened on, hands a confirm to the progress
 * dialog as an `attributes` operation on the paths read at open, and comes down on cancel (with a
 * refocus) or close (without one, saying whether it was up).
 */

import { describe, expect, it, vi } from 'vitest'
import type { AttributeChangeRequest } from '#lib/ipc/bindings.js'
import { createAttributesDialog } from './attributes-dialog.svelte'
import type { AttributesDialogPropsData, OperationStartVerdict, TransferProgressPropsData } from './dialog-props'

const opening: AttributesDialogPropsData = {
  sourcePaneSide: 'right',
  read: () => Promise.resolve({ kind: 'nothing' }),
  sourcePaths: ['/Users/test_user_1/notes.txt', '/Users/test_user_1/photos'],
  sourceFolderPath: '/Users/test_user_1',
  sourceVolumeId: 'root',
  fileCount: 1,
  folderCount: 1,
  initiator: 'aiClient',
}

const change: AttributeChangeRequest = {
  modeOn: 0o040,
  modeOff: 0o002,
  flagsOn: ['locked'],
  flagsOff: [],
  dosOn: [],
  dosOff: [],
  smartExecute: false,
  inside: 'files',
}

function setup(verdict: OperationStartVerdict = 'started') {
  const startBirthOperation = vi.fn<(props: TransferProgressPropsData) => OperationStartVerdict>(() => verdict)
  const onRefocus = vi.fn()
  const dialog = createAttributesDialog({ startBirthOperation, onRefocus })
  return { dialog, startBirthOperation, onRefocus }
}

describe('createAttributesDialog', () => {
  it('starts closed and holds what it opened on', () => {
    const { dialog } = setup()
    expect(dialog.props).toBeNull()
    dialog.show(opening)
    expect(dialog.props).toBe(opening)
  })

  it('hands the confirm to the progress dialog as an attributes operation on the paths read at open', () => {
    const { dialog, startBirthOperation, onRefocus } = setup()
    dialog.show(opening)
    dialog.confirm(change)

    expect(dialog.props).toBeNull()
    expect(startBirthOperation).toHaveBeenCalledOnce()
    expect(startBirthOperation).toHaveBeenCalledWith({
      operationType: 'attributes',
      sourcePaths: opening.sourcePaths,
      sourceFolderPath: opening.sourceFolderPath,
      sourcePaneSide: 'right',
      sourceVolumeId: 'root',
      previewId: null,
      fileCount: 1,
      folderCount: 1,
      initiator: 'aiClient',
      duplicateFollowUp: 'nothing',
      attributesChange: change,
    })
    // The progress dialog takes focus from here; the slot doesn't refocus the pane.
    expect(onRefocus).not.toHaveBeenCalled()
  })

  it('takes itself down even when the progress slot is occupied (the birth start says so)', () => {
    const { dialog, startBirthOperation } = setup({ blockedBy: 'about' })
    dialog.show(opening)
    dialog.confirm(change)
    expect(startBirthOperation).toHaveBeenCalledOnce()
    expect(dialog.props).toBeNull()
  })

  it('ignores a confirm with nothing open, so a double confirm starts one operation', () => {
    const { dialog, startBirthOperation } = setup()
    dialog.confirm(change)
    expect(startBirthOperation).not.toHaveBeenCalled()

    dialog.show(opening)
    dialog.confirm(change)
    dialog.confirm(change)
    expect(startBirthOperation).toHaveBeenCalledOnce()
  })

  it('cancels back to the pane: closes and refocuses, starting nothing', () => {
    const { dialog, startBirthOperation, onRefocus } = setup()
    dialog.show(opening)
    dialog.cancel()
    expect(dialog.props).toBeNull()
    expect(onRefocus).toHaveBeenCalledOnce()
    expect(startBirthOperation).not.toHaveBeenCalled()
  })

  it('closes without a refocus and says whether it was up', () => {
    const { dialog, onRefocus } = setup()
    expect(dialog.close()).toBe(false)
    dialog.show(opening)
    expect(dialog.close()).toBe(true)
    expect(dialog.props).toBeNull()
    expect(dialog.close()).toBe(false)
    expect(onRefocus).not.toHaveBeenCalled()
  })
})
