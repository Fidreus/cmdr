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
    const finish = keys.begin({ opensTransferDialog: true })
    expect(keys.hold(key('Enter'))).toBe(true)
    expect(keys.hold(key('Enter'))).toBe(true)
    expect(finish().key).toBe('Enter')
    expect(finish()).toEqual({ operations: [] })
    // The press is over: Enter is the pane's again.
    expect(keys.hold(key('Enter'))).toBe(false)
  })

  it('lets Escape win over an Enter, whichever came first', () => {
    const keys = createPendingPressKeys()
    let finish = keys.begin({ opensTransferDialog: true })
    keys.hold(key('Enter'))
    keys.hold(key('Escape'))
    expect(finish().key).toBe('Escape')

    finish = keys.begin({ opensTransferDialog: true })
    keys.hold(key('Escape'))
    keys.hold(key('Enter'))
    expect(finish().key).toBe('Escape')
  })

  it('leaves every other key, and a modified Enter or Escape, to the pane', () => {
    const keys = createPendingPressKeys()
    const finish = keys.begin({ opensTransferDialog: true })
    expect(keys.hold(key('ArrowDown'))).toBe(false)
    expect(keys.hold(key('a'))).toBe(false)
    expect(keys.hold(key('Enter', { metaKey: true }))).toBe(false)
    expect(keys.hold(key('Escape', { shiftKey: true }))).toBe(false)
    expect(finish()).toEqual({ operations: [] })
  })

  it('gives a newer press the keys, and an older press finishing late takes none of them', () => {
    const keys = createPendingPressKeys()
    const first = keys.begin({ opensTransferDialog: true })
    keys.hold(key('Enter'))
    const second = keys.begin({ opensTransferDialog: true })
    expect(first()).toEqual({ operations: [] })
    // The older press ending doesn't stop the newer one holding keys.
    expect(keys.hold(key('Escape'))).toBe(true)
    expect(second().key).toBe('Escape')
  })

  it('holds the operations given while a press waits, in order, and none otherwise', () => {
    const keys = createPendingPressKeys()
    expect(keys.holdOperation('copy')).toBe(false)
    const finish = keys.begin({ opensTransferDialog: true })
    expect(keys.holdOperation('copy')).toBe(true)
    expect(keys.holdOperation('move')).toBe(true)
    expect(finish()).toEqual({ operations: ['copy', 'move'] })
    expect(keys.holdOperation('move')).toBe(false)
  })

  it('takes an operation after an Enter without keeping it, so it changes nothing the Enter confirmed', () => {
    const keys = createPendingPressKeys()
    const finish = keys.begin({ opensTransferDialog: true })
    keys.holdOperation('move')
    keys.hold(key('Enter'))
    expect(keys.holdOperation('copy')).toBe(true)
    expect(finish()).toEqual({ key: 'Enter', operations: ['move'] })
  })

  it('drops the operations under an Escape', () => {
    const keys = createPendingPressKeys()
    const finish = keys.begin({ opensTransferDialog: true })
    keys.holdOperation('move')
    keys.hold(key('Escape'))
    keys.holdOperation('copy')
    expect(finish()).toEqual({ key: 'Escape', operations: [] })
  })
})
