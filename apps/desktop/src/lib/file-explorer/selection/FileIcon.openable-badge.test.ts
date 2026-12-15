/**
 * The openable badge on an archive's or a document package's icon (`openable-badge.ts` picks it):
 * the right glyph, in the free corner, silent to a screen reader (the row's name says "archive"),
 * and a tooltip for a pointer that's only built when it shows.
 */
import { describe, it, expect, vi, afterEach } from 'vitest'
import { mount, unmount, flushSync } from 'svelte'

vi.mock('#lib/icon-cache.js', async () => {
  const { writable } = await import('svelte/store')
  return {
    getCachedIcon: () => '/icons/stub.svg',
    getCachedCustomFolderIcon: () => undefined,
    iconCacheVersion: writable(0),
  }
})

vi.mock('#lib/settings/reactive-settings.svelte.js', () => ({
  getFileSizeFormat: () => 'binary',
  getIsCmdrGold: () => false,
}))

import FileIcon from './FileIcon.svelte'
import type { OpenableBadge } from '../pane/opening/openable-badge'

const zipEntry = {
  name: 'backup.zip',
  path: '/test/backup.zip',
  isDirectory: false,
  isSymlink: false,
  isArchive: true,
  iconId: 'ext:zip',
  permissions: 420,
  owner: 'test',
  group: 'staff',
}

const targets: Array<{ instance: ReturnType<typeof mount>; target: HTMLElement }> = []

function render(props: Record<string, unknown>): HTMLElement {
  const target = document.createElement('div')
  document.body.appendChild(target)
  const instance = mount(FileIcon, { target, props: props as never })
  flushSync()
  targets.push({ instance, target })
  return target
}

afterEach(() => {
  for (const { instance, target } of targets.splice(0)) {
    void unmount(instance)
    target.remove()
  }
})

describe('FileIcon openable badge', () => {
  it('draws no badge for a row without one', () => {
    const target = render({ file: zipEntry })
    expect(target.querySelector('.openable-badge')).toBeNull()
  })

  it('draws the zip glyph for an archive and the box for a package, hidden from screen readers', () => {
    const tooltip = vi.fn(() => 'This is an archive.')
    const archive: OpenableBadge = { kind: 'archive', tooltip }
    const zip = render({ file: zipEntry, openableBadge: archive })
    const badge = zip.querySelector('.openable-badge')
    expect(badge?.getAttribute('aria-hidden')).toBe('true')
    expect(badge?.getAttribute('data-kind')).toBe('archive')
    // Built only on show, never per render.
    expect(tooltip).not.toHaveBeenCalled()

    const pkg = render({ file: { ...zipEntry, name: 'a.docx' }, openableBadge: { kind: 'package', tooltip } })
    expect(pkg.querySelector('.openable-badge')?.getAttribute('data-kind')).toBe('package')
  })

  it('moves to the top-left corner when a symlink or sync badge holds the bottom-right', () => {
    const badge: OpenableBadge = { kind: 'archive', tooltip: () => '' }
    const plain = render({ file: zipEntry, openableBadge: badge })
    expect(plain.querySelector('.openable-badge')?.classList.contains('is-top-left')).toBe(false)
    const linked = render({ file: { ...zipEntry, isSymlink: true }, openableBadge: badge })
    expect(linked.querySelector('.openable-badge')?.classList.contains('is-top-left')).toBe(true)
    const synced = render({ file: zipEntry, openableBadge: badge, syncStatus: 'synced' })
    expect(synced.querySelector('.openable-badge')?.classList.contains('is-top-left')).toBe(true)
  })
})
