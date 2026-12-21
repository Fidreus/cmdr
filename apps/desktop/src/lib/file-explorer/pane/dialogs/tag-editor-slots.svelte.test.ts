import { describe, expect, it, vi } from 'vitest'
import type { TagRenameRequest } from '#lib/ipc/bindings.js'
import type { OperationStartVerdict, TransferProgressPropsData } from './dialog-props'
import { createTagEditorSlots, type TagEditorOpening } from './tag-editor-slots.svelte'

function setup() {
  const startBirthOperation = vi.fn<(props: TransferProgressPropsData) => OperationStartVerdict>(() => 'started')
  const onRefocus = vi.fn()
  return { slots: createTagEditorSlots({ startBirthOperation, onRefocus }), startBirthOperation, onRefocus }
}

function opening(): TagEditorOpening {
  return {
    anchor: document.createElement('div'),
    listingId: 'l1',
    paths: ['/a', '/b'],
    itemName: null,
    volumeId: 'root',
    folderPath: '/folder',
    sourcePaneSide: 'right',
  }
}

const REQUEST: TagRenameRequest = { from: 'Old', to: 'New', mergeColor: null, scope: 'thisFolder', folder: '/folder' }

describe('tag editor slots', () => {
  it('starts closed', () => {
    const { slots } = setup()
    expect(slots.editor).toBeNull()
    expect(slots.rename).toBeNull()
    expect(slots.isOpen).toBe(false)
  })

  it('holds the editor while it is up and refocuses the pane when it closes', () => {
    const { slots, onRefocus } = setup()
    const opened = opening()
    slots.showEditor(opened)
    expect(slots.editor).toBe(opened)
    expect(slots.isOpen).toBe(true)
    slots.closeEditor()
    expect(slots.editor).toBeNull()
    expect(slots.isOpen).toBe(false)
    expect(onRefocus).toHaveBeenCalledTimes(1)
  })

  it('swaps the editor for the rename dialog, carrying the volume, folder, and pane side', () => {
    const { slots, onRefocus } = setup()
    slots.showEditor(opening())
    slots.showRename({ name: 'Old', color: 6 })
    expect(slots.editor).toBeNull()
    expect(slots.rename).toEqual({
      tag: { name: 'Old', color: 6 },
      volumeId: 'root',
      folderPath: '/folder',
      sourcePaneSide: 'right',
    })
    expect(slots.isOpen).toBe(true)
    // The swap keeps the panes' keys held, so no refocus yet.
    expect(onRefocus).not.toHaveBeenCalled()
  })

  it('ignores a rename request when no editor is up', () => {
    const { slots } = setup()
    slots.showRename({ name: 'Old', color: 6 })
    expect(slots.rename).toBeNull()
    expect(slots.isOpen).toBe(false)
  })

  it('starts the rename as a tag operation through the birth start on confirm', () => {
    const { slots, startBirthOperation } = setup()
    slots.showEditor(opening())
    slots.showRename({ name: 'Old', color: 6 })
    slots.confirmRename(REQUEST, 12)
    expect(slots.rename).toBeNull()
    expect(startBirthOperation).toHaveBeenCalledTimes(1)
    expect(startBirthOperation.mock.calls[0][0]).toMatchObject({
      operationType: 'tag',
      sourcePaths: ['/folder'],
      sourceFolderPath: '/folder',
      sourcePaneSide: 'right',
      sourceVolumeId: 'root',
      previewId: null,
      fileCount: 12,
      folderCount: 0,
      initiator: 'user',
      duplicateFollowUp: 'nothing',
      tagRename: REQUEST,
    })
  })

  it('starts nothing on confirm when the rename dialog is not up', () => {
    const { slots, startBirthOperation } = setup()
    slots.confirmRename(REQUEST, 3)
    expect(startBirthOperation).not.toHaveBeenCalled()
  })

  it('cancels the rename and refocuses the pane', () => {
    const { slots, startBirthOperation, onRefocus } = setup()
    slots.showEditor(opening())
    slots.showRename({ name: 'Old', color: 6 })
    slots.cancelRename()
    expect(slots.rename).toBeNull()
    expect(slots.isOpen).toBe(false)
    expect(onRefocus).toHaveBeenCalledTimes(1)
    expect(startBirthOperation).not.toHaveBeenCalled()
  })

  it('close() takes both down without a refocus and says whether one was up', () => {
    const { slots, onRefocus } = setup()
    expect(slots.close()).toBe(false)
    slots.showEditor(opening())
    expect(slots.close()).toBe(true)
    expect(slots.editor).toBeNull()
    slots.showEditor(opening())
    slots.showRename({ name: 'Old', color: 6 })
    expect(slots.close()).toBe(true)
    expect(slots.rename).toBeNull()
    expect(onRefocus).not.toHaveBeenCalled()
  })
})
