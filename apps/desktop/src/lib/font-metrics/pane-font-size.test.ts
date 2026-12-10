import { readFileSync } from 'node:fs'
import path from 'node:path'
import { afterEach, describe, expect, it } from 'vitest'
import {
  HOUSE_FONT_SYSTEM,
  HOUSE_PANE_FONT_SIZE_PX,
  WINDOWS_FONT_SYSTEM,
  houseFontSystem,
  paneCanvasFont,
  paneFontFamily,
  paneFontWeight,
  paneFontPx,
  parsePaneFontSize,
} from './pane-font-size'

/** The `--font-size-pane` value a stylesheet declares (the first one, comments stripped). */
function declaredPaneSize(file: string): number | undefined {
  const css = readFileSync(path.join(import.meta.dirname, '../..', file), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')
  const value = /--font-size-pane:\s*([^;]+);/.exec(css)?.[1]
  return value === undefined ? undefined : parsePaneFontSize(value)
}

afterEach(() => {
  document.documentElement.style.removeProperty('--font-size-pane')
})

describe('paneFontPx', () => {
  it('is the house pane size when no stylesheet resolves the token', () => {
    expect(paneFontPx(1)).toBe(13)
  })

  it('keeps the fraction the rows render at', () => {
    // Regression anchor: the Full view measured at whole pixels, so at 110% it measured
    // 14 px text that renders at 14.3 px, ~2% narrow, past its 2 px pad on a long Size cell.
    expect(paneFontPx(1.1)).toBe(14.3)
    expect(paneFontPx(1.2)).toBe(15.6)
    expect(paneFontPx(1.25)).toBe(16.25)
  })

  it('rounds to 0.01 px so it stays a stable cache key', () => {
    expect(paneFontPx(1 / 3)).toBe(4.33)
  })

  it('follows the token the active look resolves', () => {
    // The Windows look's 12px: the measurers read the token, so they can't drift from the CSS.
    document.documentElement.style.setProperty('--font-size-pane', '0.75rem')
    expect(paneFontPx(1)).toBe(12)
    expect(paneFontPx(1.2)).toBe(14.4)
  })

  it('falls back to the house size on a value it cannot parse', () => {
    document.documentElement.style.setProperty('--font-size-pane', 'calc(1rem - 3px)')
    expect(paneFontPx(1)).toBe(HOUSE_PANE_FONT_SIZE_PX)
  })
})

describe('parsePaneFontSize', () => {
  it('reads rem at 16px and px as is', () => {
    expect(parsePaneFontSize(' 0.8125rem')).toBe(13)
    expect(parsePaneFontSize('12px')).toBe(12)
    expect(parsePaneFontSize('')).toBeUndefined()
  })
})

describe('paneFontFamily', () => {
  afterEach(() => {
    document.documentElement.style.removeProperty('--font-system')
    document.documentElement.style.removeProperty('--font-pane')
    document.documentElement.removeAttribute('data-look')
  })

  it('is the house stack when no stylesheet resolves the token', () => {
    expect(paneFontFamily()).toBe(HOUSE_FONT_SYSTEM)
  })

  it("reads the pane's own token first: a theme's `pane-font`", () => {
    document.documentElement.style.setProperty('--font-system', 'serif')
    document.documentElement.style.setProperty('--font-pane', '"Menlo", monospace')
    expect(paneFontFamily()).toBe('"Menlo", monospace')
  })

  it('mirrors the Windows look `--font-system`, which `houseFontSystem` answers under it', () => {
    const css = readFileSync(path.join(import.meta.dirname, '../../app-type-motion-windows.css'), 'utf8')
    expect(/--font-system:\s*([^;]+);/.exec(css)?.[1].trim()).toBe(WINDOWS_FONT_SYSTEM)
    expect(houseFontSystem()).toBe(HOUSE_FONT_SYSTEM)
    document.documentElement.setAttribute('data-look', 'windows')
    expect(houseFontSystem()).toBe(WINDOWS_FONT_SYSTEM)
  })

  it('defaults the pane to the UI family, so a theme setting only `font` changes the pane too', () => {
    const css = readFileSync(path.join(import.meta.dirname, '../../app.css'), 'utf8')
    expect(/--font-pane:\s*([^;]+);/.exec(css)?.[1].trim()).toBe('var(--font-system)')
  })

  it('follows the stack the active look resolves', () => {
    // Regression anchor: every measurer hardcoded `-apple-system`, so under the Windows look it
    // measured a fallback font while the rows drew Segoe UI.
    document.documentElement.style.setProperty('--font-system', "'Segoe UI Variable Text', 'Segoe UI', sans-serif")
    expect(paneFontFamily()).toBe("'Segoe UI Variable Text', 'Segoe UI', sans-serif")
  })

  it('mirrors the house `--font-system` in `app.css`', () => {
    const css = readFileSync(path.join(import.meta.dirname, '../../app.css'), 'utf8')
    expect(/--font-system:\s*([^;]+);/.exec(css)?.[1].trim()).toBe(HOUSE_FONT_SYSTEM)
  })
})

describe('paneFontWeight and paneCanvasFont', () => {
  afterEach(() => {
    document.documentElement.style.removeProperty('--font-weight-pane')
    document.documentElement.style.removeProperty('--font-pane')
  })

  it('is 400 unless the token says otherwise, and ignores a value off the scale', () => {
    expect(paneFontWeight()).toBe(400)
    document.documentElement.style.setProperty('--font-weight-pane', '550')
    expect(paneFontWeight()).toBe(550)
    document.documentElement.style.setProperty('--font-weight-pane', '1000')
    expect(paneFontWeight()).toBe(400)
  })

  it('builds the Canvas shorthand from weight, size, and family, as the rows draw', () => {
    document.documentElement.style.setProperty('--font-weight-pane', '500')
    document.documentElement.style.setProperty('--font-pane', '"Menlo", monospace')
    expect(paneCanvasFont(1.2)).toBe('500 15.6px "Menlo", monospace')
  })
})

describe('the stylesheets the token lives in', () => {
  it('declares the house size in `app.css`, which the fallback mirrors', () => {
    expect(declaredPaneSize('app.css')).toBe(HOUSE_PANE_FONT_SIZE_PX)
  })

  it('keeps Explorer’s 12px under the Windows look', () => {
    expect(declaredPaneSize('app-type-motion-windows.css')).toBe(12)
  })
})
