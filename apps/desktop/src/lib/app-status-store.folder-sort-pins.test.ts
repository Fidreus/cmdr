/**
 * Folders with a sort of their own (#713), kept across restarts in `app-status.json`. A shared `disk`
 * Map backs a fake `@tauri-apps/plugin-store`, as in `app-status-store.progress-dialog.test.ts`.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest'
import { loadFolderSortPins, saveFolderSortPins, type PersistedFolderSort } from './app-status-store'

const disk = vi.hoisted(() => new Map<string, unknown>())
const readable = vi.hoisted(() => ({ value: true }))

vi.mock('@tauri-apps/plugin-store', () => ({
  load: vi.fn(() =>
    Promise.resolve({
      get: (key: string) =>
        readable.value ? Promise.resolve(disk.get(key)) : Promise.reject(new Error('disk went away')),
      set: (key: string, value: unknown) => {
        disk.set(key, value)
        return Promise.resolve()
      },
      save: () => Promise.resolve(),
    }),
  ),
}))

vi.mock('./settings/store-path', () => ({
  resolveStorePath: (name: string) => Promise.resolve(name),
}))

const PIN: PersistedFolderSort = {
  volumeId: 'root',
  path: '/Users/test_user_1/Downloads',
  sortBy: 'modified',
  sortOrder: 'descending',
}

describe('the folders with a sort of their own', () => {
  beforeEach(() => {
    disk.clear()
    readable.value = true
  })

  it('is empty until a folder was pinned', async () => {
    expect(await loadFolderSortPins()).toEqual([])
  })

  it('reads back what was saved', async () => {
    await saveFolderSortPins([PIN])
    expect(await loadFolderSortPins()).toEqual([PIN])
  })

  it('drops malformed pins and keeps the rest', async () => {
    disk.set('folderSortPins', [
      PIN,
      null,
      { ...PIN, sortBy: 'color' },
      { ...PIN, sortOrder: 'up' },
      { ...PIN, path: 3 },
    ])
    expect(await loadFolderSortPins()).toEqual([PIN])
  })

  /** An empty answer would make the next save drop every pin the user has. */
  it('throws when the store can’t be read, rather than answering empty', async () => {
    readable.value = false
    await expect(loadFolderSortPins()).rejects.toThrow()
  })
})
