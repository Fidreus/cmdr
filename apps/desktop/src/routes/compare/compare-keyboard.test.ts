/** The compare keys come from the shortcuts registry, so a rebinding moves them and an emptied list turns them off. */
import { afterEach, describe, expect, it, vi } from 'vitest'

const overrides = vi.hoisted(() => new Map<string, string[]>())

vi.mock('#lib/shortcuts/shortcuts-store.js', async (importOriginal) => {
  const actual = await importOriginal<typeof import('#lib/shortcuts/shortcuts-store.js')>()
  return {
    ...actual,
    getEffectiveShortcuts: (id: string) => overrides.get(id) ?? actual.getDefaultShortcuts(id),
  }
})

import { isMacOS } from '#lib/platform/index.js'
import { compareKeyAction } from './compare-keyboard'

const key = (k: string, mods: KeyboardEventInit = {}) =>
  new KeyboardEvent('keydown', { key: k, cancelable: true, ...mods })

afterEach(() => {
  overrides.clear()
})

describe('compareKeyAction', () => {
  it('routes the default Alt+arrows to the next and previous change', () => {
    expect(compareKeyAction(key('ArrowDown', { altKey: true }))).toEqual({ kind: 'nextChange' })
    expect(compareKeyAction(key('ArrowUp', { altKey: true }))).toEqual({ kind: 'prevChange' })
  })

  it('routes the default option chords to the four view toggles, on the physical key', () => {
    // ⌘⌥ + letter on macOS (it reports `∑` or a dead key, so the code names the key), Alt + letter elsewhere.
    const chord = (letter: string, typed: string) =>
      key(isMacOS() ? typed : letter.toLowerCase(), { altKey: true, metaKey: isMacOS(), code: `Key${letter}` })
    expect(compareKeyAction(chord('W', '∑'))).toEqual({ kind: 'toggle', option: 'ignoreWhitespace' })
    expect(compareKeyAction(chord('E', 'Dead'))).toEqual({ kind: 'toggle', option: 'ignoreLineEndings' })
    expect(compareKeyAction(chord('S', 'ß'))).toEqual({ kind: 'toggle', option: 'showAll' })
    expect(compareKeyAction(chord('G', '©'))).toEqual({ kind: 'toggle', option: 'alignChanges' })
  })

  it('leaves bare letters alone', () => {
    expect(compareKeyAction(key('w', { code: 'KeyW' }))).toBeNull()
  })

  it('leaves plain arrows to the scroller', () => {
    expect(compareKeyAction(key('ArrowDown'))).toBeNull()
    expect(compareKeyAction(key('ArrowUp'))).toBeNull()
  })

  it('follows a rebinding and drops the old key', () => {
    overrides.set('compare.nextChange', ['Ctrl+N'])

    expect(compareKeyAction(key('n', { ctrlKey: true, code: 'KeyN' }))).toEqual({ kind: 'nextChange' })
    expect(compareKeyAction(key('ArrowDown', { altKey: true }))).toBeNull()
  })

  it('an emptied list turns the key off', () => {
    overrides.set('compare.prevChange', [])

    expect(compareKeyAction(key('ArrowUp', { altKey: true }))).toBeNull()
  })
})
