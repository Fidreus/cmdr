import { afterEach, describe, expect, it } from 'vitest'
import {
  familyIdFor,
  fontFingerprint,
  forgetPaneFamilyIds,
  normalizeStack,
  paneFamilyId,
  resetPaneFontForTests,
  shortHash,
  stackForFamilyId,
  type TextWidthProbe,
} from './pane-font'
import { HOUSE_FONT_SYSTEM, WINDOWS_FONT_SYSTEM } from './pane-font-size'

/** A probe that reports `width` for every text, whatever the font. */
const fixedWidth =
  (width: number): TextWidthProbe =>
  () =>
    width

afterEach(() => {
  resetPaneFontForTests()
  document.documentElement.style.removeProperty('--font-pane')
})

describe('familyIdFor', () => {
  it("is `system` for the look's own stack, however it's quoted or spaced", () => {
    expect(familyIdFor(HOUSE_FONT_SYSTEM, HOUSE_FONT_SYSTEM, fixedWidth(100))).toBe('system')
    expect(
      familyIdFor('"Segoe UI Variable Text", "Segoe UI",system-ui, sans-serif', WINDOWS_FONT_SYSTEM, fixedWidth(1)),
    ).toBe('system')
  })

  it('hashes a theme stack into eight hex digits with no `-`, the ID separator', () => {
    expect(familyIdFor('"SF Mono", monospace', HOUSE_FONT_SYSTEM, fixedWidth(100))).toMatch(/^[0-9a-f]{8}$/)
  })

  it('is stable for the same stack and widths', () => {
    const a = familyIdFor('"SF Mono", monospace', HOUSE_FONT_SYSTEM, fixedWidth(100))
    expect(familyIdFor('"SF Mono", monospace', HOUSE_FONT_SYSTEM, fixedWidth(100))).toBe(a)
  })

  it('changes when the stack resolves to another face (a font installed or removed)', () => {
    const before = familyIdFor('"Fira Code", monospace', HOUSE_FONT_SYSTEM, fixedWidth(612))
    const after = familyIdFor('"Fira Code", monospace', HOUSE_FONT_SYSTEM, fixedWidth(655.5))
    expect(after).not.toBe(before)
  })

  it('changes with the stack, even where the widths match', () => {
    const a = familyIdFor('"Fira Code", monospace', HOUSE_FONT_SYSTEM, fixedWidth(600))
    expect(familyIdFor('"Iosevka", monospace', HOUSE_FONT_SYSTEM, fixedWidth(600))).not.toBe(a)
  })
})

describe('fontFingerprint', () => {
  it('is the normalized stack plus the probe width', () => {
    expect(fontFingerprint("'SF Mono', Monospace", fixedWidth(600.125))).toBe('sf mono, monospace|600.125')
  })

  it('still fingerprints where nothing can measure (no Canvas)', () => {
    expect(fontFingerprint('"SF Mono"', fixedWidth(Number.NaN))).toBe('sf mono|unmeasured')
  })
})

describe('normalizeStack and shortHash', () => {
  it('drop quotes, case, and spacing', () => {
    expect(normalizeStack(` "A b" ,'C',  d `)).toBe('a b, c, d')
  })

  it('hash to eight hex digits (FNV-1a)', () => {
    expect(shortHash('')).toBe('811c9dc5')
    expect(shortHash('a')).toBe('e40c292c')
  })
})

describe('paneFamilyId', () => {
  it('probes once per stack until forgotten, and remembers the stack for its ID', () => {
    document.documentElement.style.setProperty('--font-pane', '"Menlo", monospace')
    let width = 600
    const probe: TextWidthProbe = () => width
    const first = paneFamilyId(probe)
    width = 640 // a font install between two paints
    expect(paneFamilyId(probe)).toBe(first)
    forgetPaneFamilyIds()
    const second = paneFamilyId(probe)
    expect(second).not.toBe(first)
    expect(stackForFamilyId(first)).toBe('"Menlo", monospace')
    expect(stackForFamilyId(second)).toBe('"Menlo", monospace')
  })
})
