/** Which tabs may take a drop, and which may open under a held drag, kind by kind. */
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { VolumeInfo } from '../types'

const store = vi.hoisted(() => ({ volumes: [] as unknown[] }))
vi.mock('#lib/stores/volume-store.svelte.js', () => ({ getVolumes: () => store.volumes }))
vi.mock('#lib/settings/reactive-settings.svelte.js', () => ({ getShowVirtualGitPortal: () => true }))

import { canTabSpringOpen, canTabTakeDrop, canonicalDropPath } from './drop-destination'

function volume(id: string, path: string, overrides: Partial<VolumeInfo> = {}): VolumeInfo {
  return { id, name: id, path, category: 'attached_volume', isEjectable: false, mountIsReadOnly: false, ...overrides }
}

const writable = { backendCanWrite: true, canExport: true } as VolumeInfo['capabilities']
const VOLUMES = [
  volume('root', '/', { category: 'main_volume' }),
  volume('locked', '/Volumes/Locked', { mountIsReadOnly: true }),
  volume('network', 'smb://', { category: 'network' }),
  volume('sftp-up', 'sftp://up', { category: 'network', connectionState: 'direct', capabilities: writable }),
  volume('sftp-down', 'sftp://down', { category: 'network', connectionState: 'disconnected', capabilities: writable }),
  volume('sftp-saved', 'sftp://saved', { category: 'network', connectionState: 'saved' }),
  volume('mtp-ready:1', 'mtp://ready/1', { category: 'mobile_device', capabilities: writable }),
  volume('mtp-waiting:1', 'mtp://waiting/1', { category: 'mobile_device' }),
]

function tab(volumeId: string, path: string, isUnreachable = false) {
  return { volumeId, path, unreachable: isUnreachable ? { originalPath: path, retrying: false } : null }
}

beforeEach(() => {
  store.volumes = VOLUMES
})

describe('a tab under a drag', () => {
  it.each([
    // [what the tab shows, the tab, takes a drop, opens when held over]
    ['a folder', tab('root', '/Users/x/docs'), true, true],
    ['the home folder', tab('root', '~'), true, true],
    ['a folder inside a zip', tab('root', '/Users/x/a.zip/docs'), true, true],
    ['a folder on a connected server', tab('sftp-up', 'sftp://up/srv'), true, true],
    ['a phone that is ready', tab('mtp-ready:1', 'mtp://ready/1/DCIM'), true, true],
    ['search results', tab('search-results', 'search-results://s1'), false, true],
    ['a read-only disk', tab('locked', '/Volumes/Locked/x'), false, true],
    ['a folder inside a tar', tab('root', '/Users/x/a.tar/docs'), false, true],
    ['a folder inside a 7z', tab('root', '/Users/x/a.7z/docs'), false, true],
    ['a branch in the .git portal', tab('root', '/Users/x/repo/.git/branches/main'), false, true],
    ['a restic snapshot', tab('root', '/Users/x/repo/Browse snapshots/latest'), false, true],
    ['the Servers list', tab('network', 'smb://'), false, false],
    ['a server’s share list', tab('network', 'smb://testnas.local'), false, false],
    ['a tab that never came back', tab('root', '/Users/x/docs', true), false, false],
    ['a disk that is gone', tab('gone', '/Volumes/Gone/x'), false, false],
    ['a server that dropped', tab('sftp-down', 'sftp://down/srv'), false, false],
    ['a server not connected yet', tab('sftp-saved', 'sftp://saved/srv'), false, false],
    ['a phone that isn’t ready', tab('mtp-waiting:1', 'mtp://waiting/1/DCIM'), false, false],
  ])('showing %s', (_, shown, takesDrop, opens) => {
    expect(canTabTakeDrop(shown, VOLUMES)).toBe(takesDrop)
    expect(canTabSpringOpen(shown, VOLUMES)).toBe(opens)
  })
})

describe('canonicalDropPath', () => {
  it.each([
    ['~', '/Users/x', '/Users/x'],
    ['~/Documents', '/Users/x', '/Users/x/Documents'],
    ['/Volumes/Ext', '/Users/x', '/Volumes/Ext'],
    ['~/Documents', '', '~/Documents'],
  ])('spells %s with the home folder %s as %s', (path, home, expected) => {
    expect(canonicalDropPath(path, home)).toBe(expected)
  })
})
