/** Which folder a pin belongs to, what it's saved as, and that a failed read never costs a pin (#713). */
import { describe, it, expect, vi, beforeEach } from 'vitest'
import type { PersistedFolderSort } from '#lib/app-status-store.js'

const { load, save } = vi.hoisted(() => ({
  load: vi.fn<() => Promise<PersistedFolderSort[]>>(),
  save: vi.fn<(pins: PersistedFolderSort[]) => Promise<void>>(),
}))

vi.mock('#lib/app-status-store.js', () => ({ loadFolderSortPins: load, saveFolderSortPins: save }))
vi.mock('#lib/tauri-commands/index.js', async (importOriginal) => ({
  ...(await importOriginal<typeof import('#lib/tauri-commands/index.js')>()),
  getHomeFolder: () => Promise.resolve('/Users/test_user_1'),
}))
vi.mock('#lib/stores/volume-store.svelte.js', () => ({ getVolumes: () => [] }))

import {
  _resetForTesting,
  canPinFolderSort,
  folderSortPin,
  initFolderSortPins,
  isSameFolder,
  pinFolderSort,
  sortForFolder,
  unpinFolderSort,
  type PaneSort,
} from './folder-sort-pins.svelte'

const BY_NAME: PaneSort = { sortBy: 'name', sortOrder: 'ascending' }
const BY_SIZE: PaneSort = { sortBy: 'size', sortOrder: 'descending' }
const DOWNLOADS = { volumeId: 'root', path: '/Users/test_user_1/Downloads' }

beforeEach(async () => {
  vi.clearAllMocks()
  _resetForTesting()
  load.mockResolvedValue([])
  save.mockResolvedValue(undefined)
  await initFolderSortPins()
})

describe('a folder’s own sort', () => {
  it('wins over the tab’s, in that folder only', () => {
    pinFolderSort(DOWNLOADS, BY_SIZE)
    expect(sortForFolder(DOWNLOADS, BY_NAME)).toEqual(BY_SIZE)
    expect(sortForFolder({ ...DOWNLOADS, path: `${DOWNLOADS.path}/sub` }, BY_NAME)).toEqual(BY_NAME)
    expect(sortForFolder({ ...DOWNLOADS, volumeId: 'usb' }, BY_NAME)).toEqual(BY_NAME)
  })

  it('is one folder in every spelling a tab holds it in', () => {
    pinFolderSort({ volumeId: 'root', path: '~/Downloads' }, BY_SIZE)
    expect(folderSortPin(DOWNLOADS)).toEqual(BY_SIZE)
    expect(folderSortPin({ ...DOWNLOADS, path: `${DOWNLOADS.path}/` })).toEqual(BY_SIZE)
    expect(isSameFolder({ volumeId: 'root', path: '~' }, { volumeId: 'root', path: '/Users/test_user_1' })).toBe(true)
    expect(save).toHaveBeenLastCalledWith([{ ...DOWNLOADS, ...BY_SIZE }])
  })

  it('comes back after a restart, and is gone from disk once dropped', async () => {
    _resetForTesting()
    load.mockResolvedValue([{ ...DOWNLOADS, ...BY_SIZE }])
    await initFolderSortPins()
    expect(folderSortPin(DOWNLOADS)).toEqual(BY_SIZE)

    unpinFolderSort(DOWNLOADS)
    expect(folderSortPin(DOWNLOADS)).toBeNull()
    expect(save).toHaveBeenLastCalledWith([])
  })

  it('saves nothing for a folder that had none', () => {
    unpinFolderSort(DOWNLOADS)
    expect(save).not.toHaveBeenCalled()
  })

  it('never saves over pins it couldn’t read', async () => {
    _resetForTesting()
    load.mockRejectedValue(new Error('disk went away'))
    await initFolderSortPins()
    pinFolderSort(DOWNLOADS, BY_SIZE)
    expect(folderSortPin(DOWNLOADS)).toEqual(BY_SIZE)
    expect(save).not.toHaveBeenCalled()
  })
})

describe('what can have one', () => {
  it.each([
    ['root', '/Users/test_user_1', true],
    ['mtp-1', '/DCIM', true],
    ['root', '/Users/test_user_1/trip.zip/photos', true],
    ['search-results', 'search-results://sr-1', false],
    ['network', 'smb://', false],
  ])('%s %s: %s', (volumeId, path, expected) => {
    expect(canPinFolderSort({ volumeId, path })).toBe(expected)
  })
})
