import { beforeEach, describe, expect, it } from 'vitest'
import type { VolumeInfo } from '#lib/file-explorer/types.js'
import { withConventions } from '#lib/platform/test-platform.js'
import { findVolumeIdForPath, isForcedCopyDrag, isSameVolume, pickDropOperation } from './drop-operation'

// Finder's keys unless a block says otherwise.
beforeEach(() => withConventions('macos'))

const root: VolumeInfo = { id: 'boot', name: 'Macintosh HD', path: '/', category: 'main_volume', isEjectable: false }
const usb: VolumeInfo = {
  id: 'usb',
  name: 'MyDrive',
  path: '/Volumes/MyDrive',
  category: 'attached_volume',
  isEjectable: true,
}
const usbPrefix: VolumeInfo = {
  id: 'usbprefix',
  name: 'MyDrive2',
  path: '/Volumes/MyDrive2',
  category: 'attached_volume',
  isEjectable: true,
}
const volumes: VolumeInfo[] = [root, usb, usbPrefix]

// Favorites are picker-only pseudo-volumes living on the local fs (their root is
// a real local path). They must never be treated as their own volume for
// same-volume detection — a Desktop→Documents drag is local→local (Move), not
// cross-volume (Copy).
const favDesktop: VolumeInfo = {
  id: 'fav-desktop',
  name: 'Desktop',
  path: '/Users/me/Desktop',
  category: 'favorite',
  isEjectable: false,
}
const favDocuments: VolumeInfo = {
  id: 'fav-documents',
  name: 'Documents',
  path: '/Users/me/Documents',
  category: 'favorite',
  isEjectable: false,
}
const volumesWithFavorites: VolumeInfo[] = [root, favDesktop, favDocuments, usb]

const noMods = { altHeld: false, cmdHeld: false, ctrlHeld: false, shiftHeld: false }

describe('findVolumeIdForPath', () => {
  it('matches the longest-prefix volume', () => {
    expect(findVolumeIdForPath('/Volumes/MyDrive/foo.txt', volumes)).toBe('usb')
  })

  it('falls back to root for paths not under any mount', () => {
    expect(findVolumeIdForPath('/Users/test_user_10/notes.md', volumes)).toBe('boot')
  })

  it('does not match a sibling whose name is a prefix', () => {
    // /Volumes/MyDrive2/foo must not match the /Volumes/MyDrive volume
    expect(findVolumeIdForPath('/Volumes/MyDrive2/foo', volumes)).toBe('usbprefix')
  })

  it('returns null when no volume matches', () => {
    expect(findVolumeIdForPath('/Users/test_user_10', [usb])).toBeNull()
  })

  it('matches a path equal to the volume path itself', () => {
    expect(findVolumeIdForPath('/Volumes/MyDrive', volumes)).toBe('usb')
  })
})

describe('isSameVolume', () => {
  it('returns true for two paths on the boot volume', () => {
    expect(isSameVolume('/Users/a', '/Users/b/c', volumes)).toBe(true)
  })

  it('returns false for cross-volume paths', () => {
    expect(isSameVolume('/Users/a', '/Volumes/MyDrive/x', volumes)).toBe(false)
  })

  it('returns false when the source resolves to no volume', () => {
    expect(isSameVolume('/orphan', '/Users/a', [usb])).toBe(false)
  })

  it('treats two local favorites as the SAME volume (both resolve to root, not fav-*)', () => {
    // Desktop→Documents: both live on the local root. A naive longest-prefix
    // match would pick fav-desktop vs fav-documents → cross-volume → Copy. The
    // badge (and the actual drop) must show Move: it's a local→local move.
    expect(isSameVolume('/Users/me/Desktop/photo.jpg', '/Users/me/Documents', volumesWithFavorites)).toBe(true)
  })

  it('treats a favorite path and a plain root path as the same volume', () => {
    expect(isSameVolume('/Users/me/Desktop/x', '/Users/me/notes.md', volumesWithFavorites)).toBe(true)
  })
})

describe('pickDropOperation', () => {
  const baseOpts = {
    sourcePath: '/Users/a/file.txt',
    sourceLetsNothingGo: false,
    sourceInsideArchive: false,
    targetInsideArchive: false,
    targetPath: '/Users/b',
    volumes,
  }

  it('defaults to Move when source and target share a volume', () => {
    expect(pickDropOperation({ ...baseOpts, modifiers: noMods })).toBe('move')
  })

  it('defaults to Copy out of an archive, though the archive sits on the same volume', () => {
    // The drop and the drag label read the same answer: a pane-to-pane drag out of a
    // zip said Copy while dragging and then opened the Move dialog.
    const outOfZip = { ...baseOpts, sourcePath: '/Users/a/backup.zip/file.txt', sourceInsideArchive: true }
    expect(pickDropOperation({ ...outOfZip, modifiers: noMods })).toBe('copy')
    // Move is still a held key away (Cmd or Shift on a Mac).
    expect(pickDropOperation({ ...outOfZip, modifiers: { ...noMods, cmdHeld: true } })).toBe('move')
  })

  it('copies from a place that takes nothing away, whatever key is held', () => {
    const fromImage = { ...baseOpts, sourceLetsNothingGo: true }
    expect(pickDropOperation({ ...fromImage, modifiers: noMods })).toBe('copy')
    expect(pickDropOperation({ ...fromImage, modifiers: { ...noMods, cmdHeld: true } })).toBe('copy')
    expect(pickDropOperation({ ...fromImage, modifiers: { ...noMods, shiftHeld: true } })).toBe('copy')
  })

  it('defaults to Copy into an archive, though the archive sits on the same volume', () => {
    // A Move would take the original off the disk; Finder never moves into an archive.
    const intoZip = { ...baseOpts, targetPath: '/Users/b/backup.zip', targetInsideArchive: true }
    expect(pickDropOperation({ ...intoZip, modifiers: noMods })).toBe('copy')
    expect(pickDropOperation({ ...intoZip, modifiers: { ...noMods, cmdHeld: true } })).toBe('move')
    expect(pickDropOperation({ ...intoZip, modifiers: { ...noMods, shiftHeld: true } })).toBe('move')
  })

  it('defaults to Copy when source and target are on different volumes', () => {
    expect(
      pickDropOperation({
        ...baseOpts,
        targetPath: '/Volumes/MyDrive/dst',
        modifiers: noMods,
      }),
    ).toBe('copy')
  })

  it('Alt forces Copy even on same-volume drops', () => {
    expect(
      pickDropOperation({
        ...baseOpts,
        modifiers: { altHeld: true, cmdHeld: false, ctrlHeld: false, shiftHeld: false },
      }),
    ).toBe('copy')
  })

  it('Cmd forces Move even on cross-volume drops', () => {
    expect(
      pickDropOperation({
        ...baseOpts,
        targetPath: '/Volumes/MyDrive/dst',
        modifiers: { altHeld: false, cmdHeld: true, ctrlHeld: false, shiftHeld: false },
      }),
    ).toBe('move')
  })

  it('Shift forces Move even on cross-volume drops', () => {
    expect(
      pickDropOperation({
        ...baseOpts,
        targetPath: '/Volumes/MyDrive/dst',
        modifiers: { altHeld: false, cmdHeld: false, ctrlHeld: false, shiftHeld: true },
      }),
    ).toBe('move')
  })

  it('Alt beats Cmd when both are held (force-Copy wins)', () => {
    expect(
      pickDropOperation({
        ...baseOpts,
        modifiers: { altHeld: true, cmdHeld: true, ctrlHeld: false, shiftHeld: false },
      }),
    ).toBe('copy')
  })

  it('falls back to Copy when source path is missing', () => {
    expect(
      pickDropOperation({
        sourcePath: null,
        sourceLetsNothingGo: false,
        sourceInsideArchive: false,
        targetInsideArchive: false,
        targetPath: '/Users/b',
        volumes,
        modifiers: noMods,
      }),
    ).toBe('copy')
  })

  it('falls back to Copy when target path is missing', () => {
    expect(
      pickDropOperation({
        sourcePath: '/Users/a',
        sourceLetsNothingGo: false,
        sourceInsideArchive: false,
        targetInsideArchive: false,
        targetPath: null,
        volumes,
        modifiers: noMods,
      }),
    ).toBe('copy')
  })

  it('picks Move for a Desktop→Documents drag (both local, favorites must not read as cross-volume)', () => {
    expect(
      pickDropOperation({
        sourcePath: '/Users/me/Desktop/photo.jpg',
        sourceLetsNothingGo: false,
        sourceInsideArchive: false,
        targetInsideArchive: false,
        targetPath: '/Users/me/Documents',
        volumes: volumesWithFavorites,
        modifiers: noMods,
      }),
    ).toBe('move')
  })
})

describe("pickDropOperation with Explorer's keys (Windows and Linux)", () => {
  beforeEach(() => withConventions('windows'))

  const sameVolume = {
    sourcePath: '/Users/a',
    sourceLetsNothingGo: false,
    sourceInsideArchive: false,
    targetPath: '/Users/b',
    targetInsideArchive: false,
    volumes,
  }
  const crossVolume = { ...sameVolume, targetPath: '/Volumes/MyDrive/dst' }
  const held = (keys: Partial<typeof noMods>) => ({ ...noMods, ...keys })

  it('keeps the volume-aware default: Move on the same volume, Copy across', () => {
    expect(pickDropOperation({ ...sameVolume, modifiers: noMods })).toBe('move')
    expect(pickDropOperation({ ...crossVolume, modifiers: noMods })).toBe('copy')
  })

  it('Ctrl forces Copy on the same volume', () => {
    expect(pickDropOperation({ ...sameVolume, modifiers: held({ ctrlHeld: true }) })).toBe('copy')
    expect(isForcedCopyDrag(held({ ctrlHeld: true }))).toBe(true)
  })

  it('Shift forces Move across volumes', () => {
    expect(pickDropOperation({ ...crossVolume, modifiers: held({ shiftHeld: true }) })).toBe('move')
  })

  it("Ctrl+Shift (Explorer's shortcut) copies: Cmdr makes no links", () => {
    expect(pickDropOperation({ ...sameVolume, modifiers: held({ ctrlHeld: true, shiftHeld: true }) })).toBe('copy')
  })

  it("Alt (Explorer's shortcut) and the Windows key force nothing", () => {
    expect(pickDropOperation({ ...sameVolume, modifiers: held({ altHeld: true }) })).toBe('move')
    expect(pickDropOperation({ ...crossVolume, modifiers: held({ cmdHeld: true }) })).toBe('copy')
    expect(isForcedCopyDrag(held({ altHeld: true }))).toBe(false)
  })

  it('reads Linux the same way', () => {
    withConventions('gnome')
    expect(pickDropOperation({ ...sameVolume, modifiers: held({ ctrlHeld: true }) })).toBe('copy')
  })
})
