/**
 * Tests for the per-ROW capability gates (`row-capabilities.ts`): each one asks
 * the volume AND the row's own path, so an archive's insides, a `.git` portal
 * row, and a restic snapshot row answer differently from the file beside them.
 */

import { describe, it, expect, vi } from 'vitest'
import type { VolumeInfo } from '#lib/file-explorer/types.js'

// The gates read the volume store through `capabilitiesFor`. Mock it so the test
// controls the volume list.
const volumes = vi.hoisted(() => ({ list: [] as VolumeInfo[] }))
vi.mock('#lib/stores/volume-store.svelte.js', () => ({
  getVolumes: () => volumes.list,
}))

// The portal gates read the live `fileExplorer.git.showVirtualGitPortal` switch.
// Default ON, matching the setting's registry default.
const gitPortal = vi.hoisted(() => ({ on: true }))
vi.mock('#lib/settings/reactive-settings.svelte.js', () => ({
  getShowVirtualGitPortal: () => gitPortal.on,
}))

import { capabilitiesForKind } from './volume-capabilities'
import {
  rowCanChangeAttributes,
  rowCanHoldTags,
  rowIsOsVisible,
  rowIsOnPhoneOrServer,
  workingCopyVolumeOf,
} from './row-capabilities'

function vol(partial: Partial<VolumeInfo> & { id: string }): VolumeInfo {
  return {
    name: partial.id,
    path: '/',
    category: 'main_volume',
    isEjectable: false,
    ...partial,
  }
}

describe('rowCanHoldTags — the per-ROW tag gate', () => {
  const published = (canStoreXattrs: boolean) => ({
    backendCanWrite: true,
    canExport: true,
    canShareLinks: false,
    canBeIndexed: true,
    renamesCanCopy: false,
    hasOsMountFallback: false,
    canStoreXattrs,
    canChangeAttributes: false,
    opensByWorkingCopy: false,
  })

  it('follows what the backend publishes, whatever the kind', () => {
    volumes.list = [
      vol({ id: 'share', category: 'network', fsType: 'smbfs', capabilities: published(true) }),
      vol({ id: 'plain-samba', category: 'network', fsType: 'smbfs', capabilities: published(false) }),
    ]
    expect(rowCanHoldTags('share', '/Volumes/share/a.txt')).toBe(true)
    expect(rowCanHoldTags('plain-samba', '/Volumes/plain-samba/a.txt')).toBe(false)
  })

  it('says no on a phone and on the protocol-only servers before a backend publishes', () => {
    for (const kind of ['mtp', 'adb', 'sftp', 'webdav', 's3', 'nfs'] as const) {
      expect(capabilitiesForKind(kind).canStoreXattrs, kind).toBe(false)
    }
    expect(capabilitiesForKind('smb').canStoreXattrs).toBe(true)
  })

  it('takes the archive file itself, and not what is inside it', () => {
    volumes.list = [vol({ id: 'disk1', category: 'main_volume' })]
    expect(rowCanHoldTags('disk1', '/Users/me/trip.zip')).toBe(true)
    expect(rowCanHoldTags('disk1', '/Users/me/trip.zip/IMG_0001.jpg')).toBe(false)
  })

  it('says no for a row the git portal serves', () => {
    volumes.list = [vol({ id: 'disk1', category: 'main_volume' })]
    gitPortal.on = true
    expect(rowCanHoldTags('disk1', '/repo/.git/branches/main/src/main.rs')).toBe(false)
  })
})

describe('rowCanChangeAttributes — the per-ROW Change attributes gate', () => {
  const published = (canChangeAttributes: boolean) => ({
    backendCanWrite: true,
    canExport: true,
    canShareLinks: false,
    canBeIndexed: true,
    renamesCanCopy: false,
    hasOsMountFallback: false,
    canStoreXattrs: false,
    canChangeAttributes,
    opensByWorkingCopy: false,
  })

  it('follows what the backend publishes, whatever the kind', () => {
    volumes.list = [
      vol({ id: 'sftp-1', category: 'network', capabilities: published(true) }),
      vol({ id: 'phone', category: 'mobile_device', capabilities: published(false) }),
    ]
    expect(rowCanChangeAttributes('sftp-1', '/home/a.txt')).toBe(true)
    expect(rowCanChangeAttributes('phone', '/DCIM/a.jpg')).toBe(false)
  })

  it('says yes on local disks and the three servers that keep modes, before a backend publishes', () => {
    for (const kind of ['local', 'smb', 'sftp', 'nfs'] as const) {
      expect(capabilitiesForKind(kind).canChangeAttributes, kind).toBe(true)
    }
    for (const kind of ['mtp', 'adb', 'webdav', 's3', 'search-results', 'archive', 'git-portal', 'restic'] as const) {
      expect(capabilitiesForKind(kind).canChangeAttributes, kind).toBe(false)
    }
  })

  it('takes the archive file itself, and not what is inside it or a row the git portal serves', () => {
    volumes.list = [vol({ id: 'disk1', category: 'main_volume' })]
    gitPortal.on = true
    expect(rowCanChangeAttributes('disk1', '/Users/me/trip.zip')).toBe(true)
    expect(rowCanChangeAttributes('disk1', '/Users/me/trip.zip/IMG_0001.jpg')).toBe(false)
    expect(rowCanChangeAttributes('disk1', '/repo/.git/branches/main/src/main.rs')).toBe(false)
  })
})

describe('rowIsOsVisible — the per-ROW share gate', () => {
  it('says yes for an ordinary row on a local volume', () => {
    volumes.list = [vol({ id: 'disk1', category: 'main_volume' })]
    expect(rowIsOsVisible('disk1', '/Users/me/photo.jpg')).toBe(true)
  })

  it('says no for a row STRICTLY inside an archive, on the very same volume', () => {
    // An archive pane keeps the parent drive's volumeId, so the volume alone says
    // "local" and only the row's path knows there's no file behind it.
    volumes.list = [vol({ id: 'disk1', category: 'main_volume' })]
    expect(rowIsOsVisible('disk1', '/Users/me/trip.zip/IMG_0001.jpg')).toBe(false)
  })

  it('still says yes for the archive FILE itself', () => {
    // The `.zip` is an ordinary file sitting in an ordinary folder; sharing it is
    // exactly what someone wants after compressing a selection.
    volumes.list = [vol({ id: 'disk1', category: 'main_volume' })]
    expect(rowIsOsVisible('disk1', '/Users/me/trip.zip')).toBe(true)
  })

  it('says no for a row inside the virtual git portal while the portal is on', () => {
    volumes.list = [vol({ id: 'disk1', category: 'main_volume' })]
    gitPortal.on = true
    expect(rowIsOsVisible('disk1', '/repo/.git/branches/main/src/main.rs')).toBe(false)
  })

  it('says yes for that same path once the portal is switched off', () => {
    // With the portal off nothing routes it, so the path is whatever is on disk.
    volumes.list = [vol({ id: 'disk1', category: 'main_volume' })]
    gitPortal.on = false
    expect(rowIsOsVisible('disk1', '/repo/.git/branches/main/src/main.rs')).toBe(true)
    gitPortal.on = true
  })

  it("says no for a row inside a restic repo's snapshot view", () => {
    // The row is restored from the backup's packs; no file sits at that path.
    volumes.list = [vol({ id: 'disk1', category: 'main_volume' })]
    expect(rowIsOsVisible('disk1', '/r/Browse snapshots/latest/Users/me/notes.txt')).toBe(false)
    expect(rowIsOsVisible('disk1', '/r/Browse snapshots')).toBe(false)
  })

  it('says no on a phone, whatever the row looks like', () => {
    volumes.list = [vol({ id: 'mtp-1:1', category: 'mobile_device' })]
    expect(rowIsOsVisible('mtp-1:1', '/DCIM/IMG_0001.jpg')).toBe(false)
  })
})

describe('rowIsOnPhoneOrServer — a row on a volume macOS does not mount', () => {
  it('says no for an entry inside an archive on a local disk', () => {
    // Its container is a file on this Mac, though the entry itself isn't.
    volumes.list = [vol({ id: 'disk1', category: 'main_volume' })]
    expect(rowIsOnPhoneOrServer('disk1', '/Users/me/trip.zip/IMG_0001.jpg')).toBe(false)
  })

  it('says yes on a phone', () => {
    volumes.list = [vol({ id: 'mtp-1:1', category: 'mobile_device' })]
    expect(rowIsOnPhoneOrServer('mtp-1:1', '/DCIM/IMG_0001.jpg')).toBe(true)
  })

  it("says yes for a phone's row in search results, from its path", () => {
    volumes.list = []
    expect(rowIsOnPhoneOrServer('search-results', 'adb://test-device-1/sdcard/a.jpg')).toBe(true)
    expect(rowIsOnPhoneOrServer('search-results', '/Users/me/a.jpg')).toBe(false)
  })
})

describe('workingCopyVolumeOf — which server files open in another app', () => {
  const ROOT = 'sftp://test_user_1@testnas.local:22/srv'
  const sftp = vol({ id: 'sftp-nas', category: 'network', fsType: 'sftp', path: ROOT })
  const webdav = vol({ id: 'webdav-nas', category: 'network', fsType: 'webdav', path: 'webdav://testnas.local/dav' })

  it('names the volume of a file on a server, and of no phone', () => {
    volumes.list = [sftp, webdav]
    expect(workingCopyVolumeOf('sftp-nas', `${ROOT}/site.conf`)).toBe('sftp-nas')
    expect(workingCopyVolumeOf('webdav-nas', 'webdav://testnas.local/dav/a.txt')).toBe('webdav-nas')
    expect(workingCopyVolumeOf('adb-r58m', 'adb://R58M/sdcard/a.txt')).toBeNull()
  })

  it('leaves a local file to the ordinary open', () => {
    volumes.list = [vol({ id: 'disk1' })]
    expect(workingCopyVolumeOf('disk1', '/Users/me/a.txt')).toBeNull()
    expect(workingCopyVolumeOf('search-results', '/Users/me/a.txt')).toBeNull()
  })

  it('follows what the volume publishes, for a phone whose rows read like local paths, and a share', () => {
    const published = (opensByWorkingCopy: boolean) => ({
      backendCanWrite: true,
      canExport: true,
      canShareLinks: false,
      canBeIndexed: true,
      renamesCanCopy: false,
      hasOsMountFallback: false,
      canStoreXattrs: false,
      canChangeAttributes: false,
      opensByWorkingCopy,
    })
    const phone = { category: 'mobile_device' as const, fsType: 'mtp' }
    const share = { category: 'network' as const, fsType: 'smbfs' }
    volumes.list = [
      vol({ ...phone, id: 'mtp-pixel:65537', path: 'mtp://mtp-pixel/65537', capabilities: published(true) }),
      vol({ ...phone, id: 'mtp-camera:65537', path: 'mtp://mtp-camera/65537', capabilities: published(false) }),
      vol({ ...share, id: 'in-app', path: 'smb-in-app://testnas.local:445/docs', capabilities: published(true) }),
      vol({ ...share, id: 'mounted', path: '/Volumes/docs', capabilities: published(false) }),
    ]
    expect(workingCopyVolumeOf('mtp-pixel:65537', '/Documents/notes.txt')).toBe('mtp-pixel:65537')
    expect(workingCopyVolumeOf('mtp-camera:65537', '/DCIM/a.jpg')).toBeNull()
    expect(workingCopyVolumeOf('in-app', 'smb-in-app://testnas.local:445/docs/a.txt')).toBe('in-app')
    expect(workingCopyVolumeOf('mounted', '/Volumes/docs/a.txt')).toBeNull()
  })

  it('opens a file inside a zip on such a server and on this computer, a document in it included', () => {
    volumes.list = [sftp, webdav, vol({ id: 'disk1' })]
    expect(workingCopyVolumeOf('sftp-nas', `${ROOT}/trip.zip/a.txt`)).toBe('sftp-nas')
    expect(workingCopyVolumeOf('sftp-nas', `${ROOT}/trip.zip`)).toBe('sftp-nas')
    expect(workingCopyVolumeOf('webdav-nas', 'webdav://testnas.local/dav/trip.zip/a.txt')).toBe('webdav-nas')
    for (const inside of ['trip.zip/a.txt', 'trip.zip/b/letter.docx', 'letter.docx/word/document.xml']) {
      expect(workingCopyVolumeOf('disk1', `/Users/me/${inside}`), inside).toBe('disk1')
    }
    expect(workingCopyVolumeOf('disk1', '/Users/me/trip.zip')).toBeNull()
  })

  it('says no where nothing could go back: other archives, one in another, and a camera', () => {
    const camera = { id: 'mtp-camera:65537', path: 'mtp://mtp-camera/65537', category: 'mobile_device' as const }
    volumes.list = [sftp, vol({ ...camera, fsType: 'mtp' }), vol({ id: 'disk1' })]
    for (const inside of ['trip.tar.gz/a.txt', 'trip.7z/a.txt', 'trip.zip/more.zip/a.txt', 'trip.tar/more.zip/a.txt']) {
      expect(workingCopyVolumeOf('disk1', `/Users/me/${inside}`), inside).toBeNull()
      expect(workingCopyVolumeOf('sftp-nas', `${ROOT}/${inside}`), inside).toBeNull()
    }
    expect(workingCopyVolumeOf('mtp-camera:65537', '/DCIM/trip.zip/a.txt')).toBeNull()
    expect(workingCopyVolumeOf('disk1', '/Users/me/repo/.git/branches/main/trip.zip/a.txt')).toBeNull()
  })

  it('finds a search result’s own server by its path', () => {
    volumes.list = [sftp, vol({ ...sftp, id: 'sftp-deeper', path: `${ROOT}/demo` }), webdav]
    expect(workingCopyVolumeOf('search-results', `${ROOT}/site.conf`)).toBe('sftp-nas')
    expect(workingCopyVolumeOf('search-results', `${ROOT}/demo/site.conf`)).toBe('sftp-deeper')
    expect(workingCopyVolumeOf('search-results', 'webdav://testnas.local/dav/a.txt')).toBe('webdav-nas')
    expect(workingCopyVolumeOf('search-results', 'adb://R58M/sdcard/a.txt')).toBeNull()
    expect(workingCopyVolumeOf('search-results', 'sftp://gone.local/a.txt')).toBeNull()
  })
})
