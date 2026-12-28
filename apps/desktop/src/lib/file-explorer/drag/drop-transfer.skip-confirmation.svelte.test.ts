/**
 * A drop with "Skip confirmation" on, through the real dialog state: a folder nobody can vouch for gets
 * its dialog, so nobody's files land in one the transfer had to create. An inactive tab has no watcher,
 * so it can name such a folder for as long as nobody opens it.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { FilePaneAPI } from '../pane/types'

const { destinationExists } = vi.hoisted(() => ({ destinationExists: vi.fn() }))
vi.mock('#lib/tauri-commands/index.js', () => ({
  destinationExists,
  statPathsKinds: () => Promise.resolve([false]),
  storedSpellings: (_volumeId: string, paths: string[]) => Promise.resolve(paths),
  refreshListing: () => Promise.resolve(),
  onDirectoryDiff: () => Promise.resolve(() => {}),
  findFileIndex: () => Promise.resolve(null),
}))
vi.mock('#lib/stores/volume-store.svelte.js', () => ({ getVolumes: () => [ROOT_VOLUME] }))
vi.mock('#lib/ui/toast/index.js', () => ({ addToast: vi.fn() }))
vi.mock('../pane/file-operations/operation-start-gate', () => ({ operationStartIsBlocked: () => false }))
vi.mock('../pane/navigate/home-folder-guard', () => ({ passesHomeFolderGuard: () => Promise.resolve(true) }))

import { createDialogState } from '../pane/dialogs/dialog-state.svelte'
import { createPendingPressKeys } from '../pane/file-operations/pending-press-keys'
import { ROOT_VOLUME } from './drag-drop-controller.test-fixtures'
import { createDropTransfer } from './drop-transfer'

const FOLDER = '/Users/x/Projects/old'

function setup(isSkipping: boolean) {
  const pane = {
    snapshotSelectionForOperation: () => Promise.resolve(),
    getListingId: () => 'listing-1',
    getCurrentPath: () => '/Users/x/source',
  } as unknown as FilePaneAPI
  const dialogs = createDialogState({
    getLeftPaneRef: () => pane,
    getRightPaneRef: () => pane,
    getFocusedPaneRef: () => pane,
    getShowHiddenFiles: () => false,
    getExplorer: () => undefined,
    skipsConfirmations: () => isSkipping,
    onRefocus: vi.fn(),
    onOpenInEditor: vi.fn(),
  })
  const pendingPressKeys = createPendingPressKeys()
  const { handleFileDrop } = createDropTransfer({
    dialogs,
    pendingPressKeys,
    getVolumes: () => [ROOT_VOLUME],
    resolvePathVolume: () => Promise.resolve({ volume: null, timedOut: false }),
  })
  const drop = (rest: { isOffLabel?: boolean } = {}) =>
    handleFileDrop({
      paths: ['/Users/x/source/a.txt'],
      destination: { pane: 'left', volumeId: 'root', path: FOLDER },
      operation: 'move',
      sourcePaneSide: null,
      ...rest,
    })
  return { dialogs, drop, pendingPressKeys }
}

beforeEach(() => {
  destinationExists.mockReset()
})

describe('a drop with confirmations skipped', () => {
  it.each([
    ['is gone', () => Promise.resolve({ data: false, timedOut: false })],
    ['couldn’t be checked in time', () => Promise.resolve({ data: false, timedOut: true })],
    ['couldn’t be asked about', () => Promise.reject(new Error('no answer'))],
  ])('shows the dialog when the folder %s, and moves nothing', async (_, answer) => {
    destinationExists.mockImplementation(answer)
    const { dialogs, drop } = setup(true)
    await drop()
    expect(dialogs.showTransferDialog).toBe(true)
    expect(dialogs.transferDialogProps?.destinationPath).toBe(FOLDER)
    expect(dialogs.showTransferProgressDialog).toBe(false)
  })

  it('shows the dialog when the drag’s label named another folder', async () => {
    destinationExists.mockResolvedValue({ data: true, timedOut: false })
    const { dialogs, drop } = setup(true)
    await drop({ isOffLabel: true })
    expect(dialogs.showTransferDialog).toBe(true)
    expect(dialogs.showTransferProgressDialog).toBe(false)
  })

  it('starts right away when the folder is there', async () => {
    destinationExists.mockResolvedValue({ data: true, timedOut: false })
    const { dialogs, drop } = setup(true)
    await drop()
    expect(dialogs.showTransferDialog).toBe(false)
    expect(dialogs.transferProgressProps).toMatchObject({ operationType: 'move', destinationPath: FOLDER })
  })

  it('drops an Enter typed during the check, which would create the folder unseen', async () => {
    let answer: (found: { data: boolean; timedOut: boolean }) => void = () => {}
    destinationExists.mockReturnValue(new Promise((resolve) => (answer = resolve)))
    const { dialogs, drop, pendingPressKeys } = setup(true)
    const dropped = drop()
    await vi.waitFor(() => {
      expect(destinationExists).toHaveBeenCalled()
    })
    expect(pendingPressKeys.hold(new KeyboardEvent('keydown', { key: 'Enter' }))).toBe(true)
    answer({ data: false, timedOut: false })
    await dropped
    expect(dialogs.showTransferDialog).toBe(true)
    expect(dialogs.transferDialogProps?.queuedKey).toBeUndefined()
  })
})

it('asks nothing when the dialog shows anyway', async () => {
  const { dialogs, drop } = setup(false)
  await drop()
  expect(dialogs.showTransferDialog).toBe(true)
  expect(destinationExists).not.toHaveBeenCalled()
})
