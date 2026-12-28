/**
 * What a drag of our own tells the dialog about its items: the pane saw which ones are folders, so
 * the dialog says "1 folder" and reads its destination as one.
 */
import { describe, expect, it, vi } from 'vitest'

vi.mock('#lib/tauri-commands/index.js', () => ({}))
vi.mock('#lib/ui/toast/index.js', () => ({ addToast: vi.fn() }))
vi.mock('../pane/file-operations/operation-start-gate', () => ({ operationStartIsBlocked: () => false }))
vi.mock('../pane/navigate/home-folder-guard', () => ({ passesHomeFolderGuard: () => Promise.resolve(true) }))

import type { createDialogState } from '../pane/dialogs/dialog-state.svelte'
import { createPendingPressKeys } from '../pane/file-operations/pending-press-keys'
import type { DragFileInfo } from './drag-drop'
import { ROOT_VOLUME } from './drag-drop-controller.test-fixtures'
import { createDropTransfer } from './drop-transfer'

const folder: DragFileInfo = { path: '/a/photos', name: 'photos', isDirectory: true, iconId: 'dir' }
const file: DragFileInfo = { path: '/a/b.txt', name: 'b.txt', isDirectory: false, iconId: 'ext:txt' }

async function dropOwn(sourcePaths: string[], fileInfos?: DragFileInfo[]) {
  const showTransfer = vi.fn()
  const { handleFileDrop } = createDropTransfer({
    dialogs: { showTransfer, mayCreateUnseen: () => Promise.resolve(false) } as unknown as ReturnType<
      typeof createDialogState
    >,
    pendingPressKeys: createPendingPressKeys(),
    getVolumes: () => [ROOT_VOLUME],
    resolvePathVolume: () => Promise.resolve({ volume: null, timedOut: false }),
  })
  await handleFileDrop({
    paths: sourcePaths,
    destination: { pane: 'right', volumeId: 'root', path: '/dest' },
    operation: 'move',
    identity: { sourceVolumeId: 'root', sourcePaths, fileInfos, startedAt: 1 },
  })
  return showTransfer.mock.lastCall?.[0] as { fileCount: number; folderCount: number }
}

describe('a drop of our own drag', () => {
  it('counts a dragged folder as a folder', async () => {
    expect(await dropOwn(['/a/photos'], [folder])).toMatchObject({ fileCount: 0, folderCount: 1 })
  })

  it('counts files and folders apart, whatever order the pane noted them in', async () => {
    expect(await dropOwn(['/a/photos', '/a/b.txt'], [file, folder])).toMatchObject({ fileCount: 1, folderCount: 1 })
  })

  it('guesses for the whole drag when the pane had not loaded every row', async () => {
    expect(await dropOwn(['/a/photos', '/a/far-down'], [folder])).toMatchObject({ fileCount: 2, folderCount: 0 })
    expect(await dropOwn(['/a/photos'])).toMatchObject({ fileCount: 1, folderCount: 0 })
  })
})
