import { beforeEach, describe, expect, it } from 'vitest'
import { withPlatform } from '#lib/platform/test-platform.js'
import { createKeyRoadEcho, presetKeyOf as presetKeyFor, type PresetCommands } from './preset-keys'

// `formatKeyCombo` emits ⌘-form modifiers only when `isMacOS()` is true, and Vitest runs off macOS.
beforeEach(() => withPlatform('macos'))

const MULTI_RENAME: PresetCommands = { open: 'multiRename.openPresets', save: 'multiRename.savePreset' }
const SYNC: PresetCommands = { open: 'synchronizeFolders.openPresets', save: 'synchronizeFolders.savePreset' }
const presetKeyOf = (event: KeyboardEvent) => presetKeyFor(event, MULTI_RENAME)

function key(init: KeyboardEventInit): KeyboardEvent {
  return new KeyboardEvent('keydown', init)
}

describe('presetKeyOf', () => {
  it('reads F2 as opening the Presets menu', () => {
    expect(presetKeyOf(key({ key: 'F2', code: 'F2' }))).toBe('openMenu')
  })

  it('reads ⌘S as saving a preset', () => {
    expect(presetKeyOf(key({ key: 's', code: 'KeyS', metaKey: true }))).toBe('save')
  })

  it('leaves combos that only contain those keys alone', () => {
    expect(presetKeyOf(key({ key: 'F2', code: 'F2', shiftKey: true }))).toBeNull()
    expect(presetKeyOf(key({ key: 's', code: 'KeyS', metaKey: true, altKey: true }))).toBeNull()
    expect(presetKeyOf(key({ key: 's', code: 'KeyS' }))).toBeNull()
  })

  it('reads the host’s own commands', () => {
    expect(presetKeyFor(key({ key: 'F2', code: 'F2' }), SYNC)).toBe('openMenu')
    expect(presetKeyFor(key({ key: 's', code: 'KeyS', metaKey: true }), SYNC)).toBe('save')
  })

  it('never acts mid-composition', () => {
    expect(presetKeyOf(key({ key: 'F2', code: 'F2', isComposing: true }))).toBeNull()
    expect(presetKeyOf(key({ key: 's', code: 'KeyS', metaKey: true, isComposing: true }))).toBeNull()
  })
})

describe('createKeyRoadEcho', () => {
  function roads(): { at: (ms: number) => void; isEcho: ReturnType<typeof createKeyRoadEcho> } {
    let now = 0
    return { at: (ms) => (now = ms), isEcho: createKeyRoadEcho(() => now) }
  }

  it('takes the other road’s fire of the same keypress as its echo, either way round', () => {
    const a = roads()
    expect(a.isEcho('keyboard')).toBe(false)
    a.at(20)
    expect(a.isEcho('menu')).toBe(true)

    const b = roads()
    expect(b.isEcho('menu')).toBe(false)
    b.at(20)
    expect(b.isEcho('keyboard')).toBe(true)
  })

  it('lets a second press on the same road through, however fast', () => {
    const r = roads()
    expect(r.isEcho('keyboard')).toBe(false)
    r.at(5)
    expect(r.isEcho('keyboard')).toBe(false)
  })

  it('lets the other road through once the window has passed, and an echo never extends it', () => {
    const r = roads()
    expect(r.isEcho('keyboard')).toBe(false)
    r.at(200)
    expect(r.isEcho('menu')).toBe(true)
    r.at(400)
    expect(r.isEcho('menu')).toBe(false)
  })
})
