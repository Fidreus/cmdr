import { describe, it, expect } from 'vitest'
import { createPendingPressKeys } from './pending-press-keys'

function key(name: string, init: KeyboardEventInit = {}) {
  return new KeyboardEvent('keydown', { key: name, cancelable: true, ...init })
}

describe('createPendingPressKeys', () => {
  it('takes nothing while no press waits', () => {
    const keys = createPendingPressKeys()
    expect(keys.hold(key('Enter'))).toBe(false)
    expect(keys.hold(key('Escape'))).toBe(false)
  })

  it('holds one Enter for the waiting press and hands it over once', () => {
    const keys = createPendingPressKeys()
    const finish = keys.begin({ opens: 'transfer' })
    expect(keys.hold(key('Enter'))).toBe(true)
    expect(keys.hold(key('Enter'))).toBe(true)
    expect(finish().key).toBe('Enter')
    expect(finish()).toEqual({ operations: [] })
    // The press is over: Enter is the pane's again.
    expect(keys.hold(key('Enter'))).toBe(false)
  })

  it('lets Escape win over an Enter, whichever came first', () => {
    const keys = createPendingPressKeys()
    let finish = keys.begin({ opens: 'transfer' })
    keys.hold(key('Enter'))
    keys.hold(key('Escape'))
    expect(finish().key).toBe('Escape')

    finish = keys.begin({ opens: 'transfer' })
    keys.hold(key('Escape'))
    keys.hold(key('Enter'))
    expect(finish().key).toBe('Escape')
  })

  it('leaves every other key, and a modified Enter or Escape, to the pane', () => {
    const keys = createPendingPressKeys()
    const finish = keys.begin({ opens: 'transfer' })
    expect(keys.hold(key('ArrowDown'))).toBe(false)
    expect(keys.hold(key('a'))).toBe(false)
    expect(keys.hold(key('Enter', { metaKey: true }))).toBe(false)
    expect(keys.hold(key('Escape', { shiftKey: true }))).toBe(false)
    expect(finish()).toEqual({ operations: [] })
  })

  it('gives a newer press the keys, and an older press finishing late takes none of them', () => {
    const keys = createPendingPressKeys()
    const first = keys.begin({ opens: 'transfer' })
    keys.hold(key('Enter'))
    const second = keys.begin({ opens: 'transfer' })
    expect(first()).toEqual({ operations: [] })
    // The older press ending doesn't stop the newer one holding keys.
    expect(keys.hold(key('Escape'))).toBe(true)
    expect(second().key).toBe('Escape')
  })

  it('holds the operations given while a press waits, in order, and none otherwise', () => {
    const keys = createPendingPressKeys()
    expect(keys.holdOperation('copy')).toBe(false)
    const finish = keys.begin({ opens: 'transfer' })
    expect(keys.holdOperation('copy')).toBe(true)
    expect(keys.holdOperation('move')).toBe(true)
    expect(finish()).toEqual({ operations: ['copy', 'move'] })
    expect(keys.holdOperation('move')).toBe(false)
  })

  it('takes an operation after an Enter without keeping it, so it changes nothing the Enter confirmed', () => {
    const keys = createPendingPressKeys()
    const finish = keys.begin({ opens: 'transfer' })
    keys.holdOperation('move')
    keys.hold(key('Enter'))
    expect(keys.holdOperation('copy')).toBe(true)
    expect(finish()).toEqual({ key: 'Enter', operations: ['move'] })
  })

  it('drops the operations under an Escape', () => {
    const keys = createPendingPressKeys()
    const finish = keys.begin({ opens: 'transfer' })
    keys.holdOperation('move')
    keys.hold(key('Escape'))
    keys.holdOperation('copy')
    expect(finish()).toEqual({ key: 'Escape', operations: [] })
  })
})

describe('a name typed while New folder or New file waits', () => {
  function typing(...presses: KeyboardEvent[]) {
    const keys = createPendingPressKeys()
    const finish = keys.begin({ opens: 'name' })
    return { keys, finish, taken: presses.map((press) => keys.hold(press)) }
  }

  it('holds every printable key, Space and Shift included, in order', () => {
    const { finish, taken } = typing(
      key('M', { shiftKey: true }),
      key('y'),
      key(' '),
      // Shift still down from the capital: ⇧Space types a space, though Quick Look has the key.
      key(' ', { shiftKey: true }),
      key('é'),
      key('-'),
      key('2'),
    )
    expect(taken).toEqual(Array(7).fill(true))
    expect(finish()).toEqual({ typedName: 'My  é-2', operations: [] })
  })

  it('edits the held text with Backspace, down to an empty name', () => {
    expect(typing(key('a'), key('b'), key('Backspace')).finish().typedName).toBe('a')
    expect(typing(key('a'), key('Backspace'), key('Backspace')).finish().typedName).toBe('')
  })

  it('clears the name on a Backspace alone, as it would over the selected pre-fill', () => {
    const { finish, taken } = typing(key('Backspace'))
    expect(taken).toEqual([true])
    expect(finish().typedName).toBe('')
  })

  it('leaves ⌘ and ⌃ combos and keys that type nothing to the pane', () => {
    const { finish, taken } = typing(
      key('a', { metaKey: true }),
      key('a', { ctrlKey: true }),
      key('Backspace', { metaKey: true }),
      key('ArrowDown'),
      key('F5'),
      key('Tab'),
    )
    expect(taken).toEqual(Array(6).fill(false))
    expect(finish()).toEqual({ operations: [] })
  })

  it.each([{}, { shiftKey: true }])('takes and drops what follows an Enter (%o)', (held) => {
    const { finish, taken } = typing(key('a'), key('Enter', held), key('b'), key('Backspace'))
    expect(taken).toEqual([true, true, true, true])
    expect(finish().typedName).toBe('a')
  })

  it('gives the keys after an Escape back to the pane', () => {
    const { finish, taken } = typing(key('a'), key('Escape'), key('b'))
    expect(taken).toEqual([true, true, false])
    expect(finish().key).toBe('Escape')
  })

  it('holds no letters for another command', () => {
    const keys = createPendingPressKeys()
    for (const opens of ['transfer', 'delete', undefined] as const) {
      keys.begin({ opens })
      expect(keys.hold(key('a'))).toBe(false)
      expect(keys.hold(key(' '))).toBe(false)
      expect(keys.hold(key('Backspace'))).toBe(false)
    }
  })
})
