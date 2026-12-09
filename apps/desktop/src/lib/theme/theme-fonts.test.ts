import { describe, expect, it, vi } from 'vitest'
import type { TextWidthProbe } from '#lib/font-metrics/pane-font.js'

vi.mock('#lib/font-metrics/index.js', () => ({ syncPaneFont: vi.fn() }))

import { familyResolves, missingFontProblems, namedFamilies } from './theme-fonts'

/**
 * A stand-in engine: a family on `installed` draws in its own face (its width), anything else
 * falls back to the generic at the end of the font string.
 */
function engine(installed: Record<string, number>): TextWidthProbe {
  const generic: Record<string, number> = { monospace: 600, serif: 520, 'sans-serif': 540 }
  return ({ font }) => {
    const named = /"([^"]+)"/.exec(font)?.[1]
    if (named !== undefined && named in installed) return installed[named]
    const fallback = font.slice(font.lastIndexOf(' ') + 1)
    return generic[fallback] ?? Number.NaN
  }
}

describe('namedFamilies', () => {
  it('lists the quoted names of a stack and skips the generics', () => {
    expect(namedFamilies('"SF Mono", "Menlo", ui-monospace, monospace')).toEqual(['SF Mono', 'Menlo'])
    expect(namedFamilies('monospace')).toEqual([])
  })

  it('reads nothing from a value outside the grammar', () => {
    expect(namedFamilies('"Menlo"; } body {')).toEqual([])
  })
})

describe('familyResolves', () => {
  it('tells an installed face from the fallbacks', () => {
    expect(familyResolves('Menlo', engine({ Menlo: 602 }))).toBe(true)
    expect(familyResolves('Fira Code', engine({}))).toBe(false)
  })

  it("resolves a face that happens to match one fallback's width, by the others", () => {
    // Courier IS the monospace fallback on some systems: same width there, not under serif.
    expect(familyResolves('Courier', engine({ Courier: 600 }))).toBe(true)
  })

  it('never warns where nothing can measure (no Canvas)', () => {
    expect(familyResolves('Fira Code', () => Number.NaN)).toBe(true)
  })
})

describe('missingFontProblems', () => {
  it('stays quiet when one named family in a stack resolves', () => {
    const fonts = { 'pane-font': '"SF Mono", "Consolas", "DejaVu Sans Mono", monospace' }
    expect(missingFontProblems(fonts, engine({ 'DejaVu Sans Mono': 602 }))).toEqual([])
  })

  it('warns once per stack key when none resolves, naming the key and the stack', () => {
    const fonts = {
      'pane-font': '"Fira Code", "Iosevka", monospace',
      font: '"Inter", sans-serif',
      'mono-font': 'monospace',
      'pane-font-size': '14',
    }
    expect(missingFontProblems(fonts, engine({}))).toEqual([
      { at: null, kind: { type: 'fontNotInstalled', key: 'font', stack: '"Inter", sans-serif' } },
      { at: null, kind: { type: 'fontNotInstalled', key: 'pane-font', stack: '"Fira Code", "Iosevka", monospace' } },
    ])
  })

  it('never warns about a stack of generics only, or a theme with no fonts', () => {
    expect(missingFontProblems({ 'pane-font': 'ui-monospace, monospace' }, engine({}))).toEqual([])
    expect(missingFontProblems({}, engine({}))).toEqual([])
  })

  it('probes each family once, however many stacks name it', () => {
    const probe = vi.fn(engine({}))
    missingFontProblems({ font: '"Inter", sans-serif', 'pane-font': '"Inter", monospace' }, probe)
    expect(probe).toHaveBeenCalledTimes(6) // three fallbacks, twice each: base and named
  })
})
