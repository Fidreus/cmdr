import { afterEach, describe, expect, it } from 'vitest'
import { isSystemColorTag, setSystemTagColorNamesForTest } from './system-color-tags.svelte'

const seven = (red: string[]): string[][] => [[], [], ['Bíbor'], [], [], red, []]

describe('isSystemColorTag across languages', () => {
  afterEach(() => {
    setSystemTagColorNamesForTest([])
  })

  it("knows a color by every name macOS gives it, whatever Cmdr's language", () => {
    expect(isSystemColorTag({ name: 'Piros', color: 6 })).toBe(false)
    setSystemTagColorNamesForTest(seven(['Red', 'Piros', 'Röd']))
    expect(isSystemColorTag({ name: 'Piros', color: 6 })).toBe(true)
    expect(isSystemColorTag({ name: 'röd', color: 6 })).toBe(true)
    expect(isSystemColorTag({ name: 'Bíbor', color: 3 }), 'either Unicode form').toBe(true)
  })

  it('still needs the name to be THAT color', () => {
    setSystemTagColorNamesForTest(seven(['Piros']))
    expect(isSystemColorTag({ name: 'Piros', color: 4 })).toBe(false)
    expect(isSystemColorTag({ name: 'Piros', color: 0 })).toBe(false)
  })
})
