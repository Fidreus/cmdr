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
    const finish = keys.begin()
    expect(keys.hold(key('Enter'))).toBe(true)
    expect(keys.hold(key('Enter'))).toBe(true)
    expect(finish()).toBe('Enter')
    expect(finish()).toBeUndefined()
    // The press is over: Enter is the pane's again.
    expect(keys.hold(key('Enter'))).toBe(false)
  })

  it('lets Escape win over an Enter, whichever came first', () => {
    const keys = createPendingPressKeys()
    let finish = keys.begin()
    keys.hold(key('Enter'))
    keys.hold(key('Escape'))
    expect(finish()).toBe('Escape')

    finish = keys.begin()
    keys.hold(key('Escape'))
    keys.hold(key('Enter'))
    expect(finish()).toBe('Escape')
  })

  it('leaves every other key, and a modified Enter or Escape, to the pane', () => {
    const keys = createPendingPressKeys()
    const finish = keys.begin()
    expect(keys.hold(key('ArrowDown'))).toBe(false)
    expect(keys.hold(key('a'))).toBe(false)
    expect(keys.hold(key('Enter', { metaKey: true }))).toBe(false)
    expect(keys.hold(key('Escape', { shiftKey: true }))).toBe(false)
    expect(finish()).toBeUndefined()
  })

  it('gives a newer press the keys, and an older press finishing late takes none of them', () => {
    const keys = createPendingPressKeys()
    const first = keys.begin()
    keys.hold(key('Enter'))
    const second = keys.begin()
    expect(first()).toBeUndefined()
    // The older press ending doesn't stop the newer one holding keys.
    expect(keys.hold(key('Escape'))).toBe(true)
    expect(second()).toBe('Escape')
  })
})
