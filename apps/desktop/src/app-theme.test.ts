/**
 * Holds the theme layer (`app-theme.css`) to cmdr-theme's key file: every color input the payload
 * carries maps to a token the sheet declares, and the sheet reads that input. So a key added to
 * the table can't go unthemed, and a sheet edit can't orphan one. The formulas themselves are the
 * contrast checker's job (house parity and the mix cross-test, `scripts/check-a11y-contrast/`).
 */
import { describe, expect, it } from 'vitest'
import { readTokenCss } from './css-token-blocks.ts'
import themeKeys from '#lib/theme/theme-keys.generated.json'

const sheet = readTokenCss('app-theme.css').replace(/\/\*[\s\S]*?\*\//g, '')

/** Every color input with a token, minus the accent: `accent-color.ts` owns `--color-accent`. */
const themed = themeKeys.keys.filter((key) => key.type === 'color' && key.cssToken && key.valueKind !== 'accentColor')

describe('app-theme.css', () => {
  it('has inputs to check', () => {
    expect(themed.length).toBeGreaterThan(50)
  })

  it.each(themed.map((key) => [key.key, key] as const))('declares the token %s feeds, and reads it', (_, key) => {
    expect(sheet, `${key.cssToken ?? ''} is never declared`).toMatch(new RegExp(`${key.cssToken ?? ''}\\s*:`))
    expect(sheet, `${key.input ?? ''} is never read`).toMatch(new RegExp(`var\\(\\s*${key.input ?? ''}[\\s,)]`))
  })

  it('reads no input the key file lacks', () => {
    const known = new Set(themeKeys.keys.map((key) => key.input))
    const read = [...sheet.matchAll(/var\(\s*(--theme-[a-z0-9-]+)/g)].map((m) => m[1])
    expect(read.filter((input) => !known.has(input))).toEqual([])
  })
})
