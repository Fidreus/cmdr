/**
 * The three `behavior.archiveExtensions.*` settings reach what reads them: the Enter rows' lists
 * and the boundary checks in this window, Settings search, and the backend push.
 */

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { withEveryCapability } from '#lib/platform/test-platform.js'

const { setArchiveExtensionsMock } = vi.hoisted(() => ({ setArchiveExtensionsMock: vi.fn() }))

vi.mock('#lib/settings/settings-store.js', async () => {
  const { fakeSettingsStore } = await import('./sections/archive-extensions.test-helpers')
  return fakeSettingsStore.module
})
vi.mock('#lib/tauri-commands/index.js', () => ({ setArchiveExtensions: setArchiveExtensionsMock }))

import { fakeSettingsStore as store } from './sections/archive-extensions.test-helpers'
import {
  followArchiveExtensionSettings,
  pushArchiveExtensionsToBackend,
  resetArchiveExtensionSyncForTests,
} from './archive-extensions-sync'
import { searchSettings } from './settings-search'
import {
  applyArchiveExtensionDeltas,
  rowExtensions,
} from '#lib/file-explorer/pane/opening/archive-extension-state.svelte.js'
import { NO_DELTAS } from '#lib/file-explorer/pane/opening/archive-extension-lists.js'
import { hasSupportedArchiveExtension } from '#lib/file-explorer/pane/volume/archive-paths.js'

withEveryCapability()

const hitIds = (query: string): string[] => searchSettings(query).map((result) => result.entry.id)

beforeEach(() => {
  store.reset()
  setArchiveExtensionsMock.mockReset()
  resetArchiveExtensionSyncForTests()
})

afterEach(() => {
  applyArchiveExtensionDeltas(NO_DELTAS)
})

describe('followArchiveExtensionSettings', () => {
  it('applies the stored lists at once', () => {
    store.values.set('behavior.archiveExtensions.ooxml', ['+ktmod', '-cbr'])
    followArchiveExtensionSettings()
    expect(rowExtensions('ooxml')).toContain('ktmod')
    expect(hasSupportedArchiveExtension('pack.ktmod')).toBe(true)
    expect(hasSupportedArchiveExtension('issue.cbr')).toBe(false)
  })

  it('follows a change, and Settings search finds the new extension on both of its rows', () => {
    followArchiveExtensionSettings()
    searchSettings('ktmod') // builds the index before the change
    store.setSetting('behavior.archiveExtensions.ooxml', ['+ktmod'])

    expect(rowExtensions('ooxml')).toContain('ktmod')
    const hits = hitIds('ktmod')
    expect(hits).toContain('behavior.archiveExtensions.ooxml')
    expect(hits).toContain('behavior.archiveEnter.ooxml')
  })

  it('drops a removed extension from search', () => {
    followArchiveExtensionSettings()
    expect(hitIds('cbr')).toContain('behavior.archiveExtensions.ooxml')
    store.setSetting('behavior.archiveExtensions.ooxml', ['-cbr'])
    expect(hitIds('cbr')).not.toContain('behavior.archiveExtensions.ooxml')
  })
})

describe('pushArchiveExtensionsToBackend', () => {
  it('sends the archive rows’ fold, never the bundle row', async () => {
    store.values.set('behavior.archiveExtensions.zip', ['+war'])
    store.values.set('behavior.archiveExtensions.ooxml', ['-cbr'])
    store.values.set('behavior.archiveExtensions.bundle', ['+plugin'])
    await pushArchiveExtensionsToBackend()
    expect(setArchiveExtensionsMock).toHaveBeenCalledExactlyOnceWith({
      addedArchives: ['war'],
      addedDocuments: [],
      removed: ['cbr'],
    })
  })

  it('runs pushes one at a time and sends the final fold, so a blur that saves two rows can’t end on the first', async () => {
    let releaseFirst = (): void => {}
    setArchiveExtensionsMock.mockImplementationOnce(
      () =>
        new Promise<void>((resolve) => {
          releaseFirst = resolve
        }),
    )
    store.values.set('behavior.archiveExtensions.zip', ['+war'])
    const first = pushArchiveExtensionsToBackend()
    await Promise.resolve()
    // While the first is in flight, the blur saves both rows: two calls, one push.
    store.values.set('behavior.archiveExtensions.zip', ['+war', '+ktmod'])
    const second = pushArchiveExtensionsToBackend()
    store.values.set('behavior.archiveExtensions.ooxml', ['+odt'])
    const third = pushArchiveExtensionsToBackend()
    expect(third).toBe(second)
    expect(setArchiveExtensionsMock).toHaveBeenCalledTimes(1)
    releaseFirst()
    await Promise.all([first, second, third])
    expect(setArchiveExtensionsMock).toHaveBeenCalledTimes(2)
    expect(setArchiveExtensionsMock).toHaveBeenLastCalledWith({
      addedArchives: ['ktmod', 'war'],
      addedDocuments: ['odt'],
      removed: [],
    })
  })

  it('never throws when the backend refuses, so the startup pushes after it still run', async () => {
    setArchiveExtensionsMock.mockRejectedValueOnce(new Error('no such command'))
    await expect(pushArchiveExtensionsToBackend()).resolves.toBeUndefined()
  })
})
