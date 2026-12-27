import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('#lib/file-operations/delete/ask-finder.js', () => ({
  offersAskFinder: (paths: string[]) => paths.length > 0,
}))

import { createAskFinderStarts } from './ask-finder-starts'
import type { TransferProgressPropsData } from './dialog-props'
import type { FilePaneAPI } from '../types'
import type { TrashRefusedItems } from '#lib/ipc/bindings.js'

const FOLDER = '/Users/test_user_1/docs'
const trash: TransferProgressPropsData = {
  operationType: 'trash',
  sourcePaths: [`${FOLDER}/a.txt`, `${FOLDER}/b.txt`],
  sourceFolderPath: FOLDER,
  sourcePaneSide: 'left',
  previewId: 'preview-1',
  sourceVolumeId: 'root',
  initiator: 'user',
  duplicateFollowUp: 'nothing',
}
const refused = { itemCount: 1, finderMayTrash: [`${FOLDER}/b.txt`] } as unknown as TrashRefusedItems

const startBirthOperation = vi.fn(() => 'started' as const)
const startInBackground = vi.fn()

function starts({ slotTaken = false, rightPath = '/' } = {}) {
  return createAskFinderStarts({
    getRightPaneRef: () => ({ getCurrentPath: () => rightPath }) as unknown as FilePaneAPI,
    progressSlotTaken: () => slotTaken,
    startBirthOperation,
    startInBackground,
  })
}

describe('asking Finder after a partly refused trash', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('offers nothing with no birth props, or with nothing Finder may take', () => {
    expect(starts().askFinderAction(null, refused)).toBeNull()
    expect(starts().askFinderAction(trash, null)).toBeNull()
  })

  it('trashes exactly the refused items, in the progress dialog', () => {
    starts().askFinderAction(trash, refused)?.()
    expect(startBirthOperation).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ sourcePaths: [`${FOLDER}/b.txt`], previewId: null, askFinderToTrash: true }),
    )
    expect(startInBackground).not.toHaveBeenCalled()
  })

  it('runs in the background while the progress dialog is taken', () => {
    starts({ slotTaken: true }).askFinderAction(trash, refused)?.()
    expect(startBirthOperation).not.toHaveBeenCalled()
    expect(startInBackground).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ startInBackground: true }))
  })

  it.each([
    { rightPath: FOLDER, side: 'right' },
    { rightPath: '/', side: 'left' },
  ])('starts an adopted trash from its own folder, for the $side pane', ({ rightPath, side }) => {
    starts({ rightPath }).askFinderWithoutBirth([`${FOLDER}/b.txt`])
    expect(startInBackground).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ sourceFolderPath: FOLDER, sourcePaneSide: side, askFinderToTrash: true }),
    )
  })
})
