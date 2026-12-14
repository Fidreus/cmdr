import { beforeEach, describe, expect, it, vi } from 'vitest'
import { withPlatform } from '#lib/platform/test-platform.js'

import { handleRawSearchKey, type RawSearchKeyTarget } from './viewer-raw-search-keys'

function target(overrides: Partial<RawSearchKeyTarget> = {}): RawSearchKeyTarget {
  return {
    searchVisible: true,
    searchStatus: 'done',
    hexInput: true,
    openSearch: vi.fn(),
    closeSearch: vi.fn(),
    stopSearch: vi.fn(),
    findNext: vi.fn(),
    findPrev: vi.fn(),
    toggleHexInput: vi.fn(),
    toggleCaseSensitive: vi.fn(),
    ...overrides,
  }
}

function key(init: KeyboardEventInit): KeyboardEvent {
  return new KeyboardEvent('keydown', init)
}

beforeEach(() => withPlatform('macos'))

describe('handleRawSearchKey', () => {
  it('opens the bar on ⌘F, closed or not', () => {
    const search = target({ searchVisible: false })
    expect(handleRawSearchKey(key({ key: 'f', code: 'KeyF', metaKey: true }), search)).toBe(true)
    expect(search.openSearch).toHaveBeenCalled()
  })

  it('leaves every other key alone while the bar is closed, so Escape still closes the window', () => {
    const search = target({ searchVisible: false })
    expect(handleRawSearchKey(key({ key: 'Escape' }), search)).toBe(false)
    expect(handleRawSearchKey(key({ key: 'Enter' }), search)).toBe(false)
    expect(search.closeSearch).not.toHaveBeenCalled()
  })

  it('steps with Enter and ⇧Enter', () => {
    const search = target()
    expect(handleRawSearchKey(key({ key: 'Enter' }), search)).toBe(true)
    expect(handleRawSearchKey(key({ key: 'Enter', shiftKey: true }), search)).toBe(true)
    expect(search.findNext).toHaveBeenCalledTimes(1)
    expect(search.findPrev).toHaveBeenCalledTimes(1)
    // ⌘Enter is no step.
    expect(handleRawSearchKey(key({ key: 'Enter', metaKey: true }), search)).toBe(false)
  })

  it('stops a running search on Escape, else closes the bar', () => {
    const running = target({ searchStatus: 'running' })
    handleRawSearchKey(key({ key: 'Escape' }), running)
    expect(running.stopSearch).toHaveBeenCalled()
    expect(running.closeSearch).not.toHaveBeenCalled()

    const done = target()
    handleRawSearchKey(key({ key: 'Escape' }), done)
    expect(done.closeSearch).toHaveBeenCalled()
  })

  it('flips hex input on ⌘⌥X, and case only for a text query', () => {
    const hex = target()
    expect(handleRawSearchKey(key({ key: '≈', code: 'KeyX', metaKey: true, altKey: true }), hex)).toBe(true)
    expect(hex.toggleHexInput).toHaveBeenCalled()
    expect(handleRawSearchKey(key({ key: 'ç', code: 'KeyC', metaKey: true, altKey: true }), hex)).toBe(true)
    expect(hex.toggleCaseSensitive).not.toHaveBeenCalled()

    const text = target({ hexInput: false })
    handleRawSearchKey(key({ key: 'ç', code: 'KeyC', metaKey: true, altKey: true }), text)
    expect(text.toggleCaseSensitive).toHaveBeenCalled()
  })
})
