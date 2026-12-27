import { beforeEach, describe, expect, it, vi } from 'vitest'

const { moveCursorToNewFolder } = vi.hoisted(() => ({ moveCursorToNewFolder: vi.fn(() => Promise.resolve()) }))
vi.mock('#lib/file-operations/mkdir/new-folder-operations.js', () => ({ moveCursorToNewFolder }))
vi.mock('#lib/tauri-commands/index.js', () => ({ findFileIndex: vi.fn(), onDirectoryDiff: vi.fn() }))

import { createNewItemDialogs } from './new-item-dialogs.svelte'
import type { NewFolderDialogPropsData } from './dialog-props'
import type { FilePaneAPI } from '../types'

const onRefocus = vi.fn()
const onOpenInEditor = vi.fn()

function pane(listingId: string) {
  return { getListingId: () => listingId, hasParentEntry: () => true } as unknown as FilePaneAPI
}
const left = pane('left-listing')
const right = pane('right-listing')

function dialogs() {
  return createNewItemDialogs({
    getLeftPaneRef: () => left,
    getRightPaneRef: () => right,
    getShowHiddenFiles: () => false,
    onRefocus,
    onOpenInEditor,
  })
}

function opening(side: 'left' | 'right', currentPath = '/Users/test_user_1/docs'): NewFolderDialogPropsData {
  return {
    pane: side,
    currentPath,
    listingId: `${side}-listing`,
    showHiddenFiles: false,
    initialName: '',
    volumeId: 'root',
    initiator: 'user',
  }
}

describe('the New folder and New file dialogs', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('lands the cursor on the new folder in the pane it was made in', () => {
    const slots = dialogs()
    slots.showNewFolder(opening('right'))
    expect(slots.showNewFolderDialog).toBe(true)
    expect(slots.newFolderDialogProps?.pane).toBe('right')

    slots.handleNewFolderCreated('photos')
    expect(slots.showNewFolderDialog).toBe(false)
    expect(slots.newFolderDialogProps).toBeNull()
    expect(onRefocus).toHaveBeenCalledOnce()
    expect(moveCursorToNewFolder).toHaveBeenCalledExactlyOnceWith(
      'right-listing',
      'photos',
      right,
      true,
      false,
      expect.anything(),
      expect.anything(),
    )
  })

  it('opens a new file in the editor once it is made', () => {
    const slots = dialogs()
    slots.showNewFile(opening('left'))
    expect(slots.showNewFileDialog).toBe(true)
    expect(slots.newFileDialogProps?.pane).toBe('left')

    slots.handleNewFileCreated('notes.txt')
    expect(slots.showNewFileDialog).toBe(false)
    expect(moveCursorToNewFolder).toHaveBeenCalledOnce()
    expect(onOpenInEditor).toHaveBeenCalledExactlyOnceWith('/Users/test_user_1/docs/notes.txt')
  })

  it('never opens a file made inside an archive, which has no path an editor could read', () => {
    const slots = dialogs()
    slots.showNewFile(opening('left', '/Users/test_user_1/docs/old.zip/inner'))
    slots.handleNewFileCreated('notes.txt')
    expect(moveCursorToNewFolder).toHaveBeenCalledOnce()
    expect(onOpenInEditor).not.toHaveBeenCalled()
  })

  it('gives focus back on a cancel, and makes nothing', () => {
    const slots = dialogs()
    slots.showNewFolder(opening('left'))
    slots.handleNewFolderCancel()
    slots.showNewFile(opening('left'))
    slots.handleNewFileCancel()
    expect(slots.showNewFolderDialog || slots.showNewFileDialog).toBe(false)
    expect(onRefocus).toHaveBeenCalledTimes(2)
    expect(moveCursorToNewFolder).not.toHaveBeenCalled()
  })

  it('says whether it took a dialog down, and leaves the focus to the caller', () => {
    const slots = dialogs()
    expect(slots.close()).toBe(false)
    slots.showNewFolder(opening('left'))
    expect(slots.close()).toBe(true)
    expect(slots.showNewFolderDialog).toBe(false)
    expect(onRefocus).not.toHaveBeenCalled()
  })
})
