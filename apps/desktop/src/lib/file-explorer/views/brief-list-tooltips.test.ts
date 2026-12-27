import { afterEach, describe, expect, it } from 'vitest'
import { _setLocaleForTests } from '#lib/intl/locale.js'
import { tString } from '#lib/intl/messages.svelte.js'
import type { FileEntry } from '../types'
import { buildDirTooltip } from './brief-list-tooltips'

const folder: FileEntry = {
  name: 'test-folder',
  path: '/dir/test-folder',
  isDirectory: true,
  isSymlink: false,
  permissions: 0o755,
  owner: 'me',
  group: 'staff',
  iconId: 'dir',
  recursiveSize: 1_000_000_000,
  recursivePhysicalSize: 1_000,
  recursiveFileCount: 1,
  recursiveDirCount: 0,
  shownSize: { logical: 1_000_000_000, physical: 1_000, smart: 1_000, onDiskDiffers: true },
}

afterEach(() => {
  _setLocaleForTests(null)
})

describe('buildDirTooltip on a folder whose sizes differ', () => {
  const html = (showSizeMismatchWarning: boolean) => {
    const tip = buildDirTooltip(folder, { isSizeUpdating: () => false, showSizeMismatchWarning })
    return typeof tip === 'object' ? tip.html : (tip ?? '')
  }

  it('opens with the warning in the language of the app', () => {
    const english = tString('fileExplorer.dirSize.mismatchTooltipPrefix')
    _setLocaleForTests('de')
    const german = tString('fileExplorer.dirSize.mismatchTooltipPrefix')

    expect(german).not.toBe(english)
    expect(html(true).startsWith(`${german}<br><br>`)).toBe(true)
  })

  it('leaves the warning out when the setting is off', () => {
    expect(html(false)).not.toContain(tString('fileExplorer.dirSize.mismatchTooltipPrefix'))
  })
})
