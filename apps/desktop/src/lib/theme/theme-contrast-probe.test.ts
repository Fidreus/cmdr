/**
 * The contrast probe over a stubbed computed-style source: what each stand-in reads, how the
 * backgrounds composite, which pairs fail and which keys and line they point at, what happens
 * when panes are missing or a color doesn't read, and the scheduling (once per paint, the stale
 * ones dropped, the house look clearing the list, panes that mount later).
 */

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import type { ActiveTheme, KeyStatus } from '#lib/ipc/bindings.js'
import {
  PAIRS,
  STAND_IN_ATTRIBUTE,
  contrastProblems,
  initThemeContrastProbe,
  keysFeeding,
  measureContrast,
  type Measurement,
  type StyleSource,
} from './theme-contrast-probe'

const mocks = vi.hoisted(() => ({
  painted: [] as (() => void)[],
  current: null as ActiveTheme | null,
  publish: vi.fn(),
}))

vi.mock('./theme', () => ({
  currentTheme: () => mocks.current,
  onThemePainted: (listener: () => void) => {
    mocks.painted.push(listener)
    return () => {
      mocks.painted = mocks.painted.filter((l) => l !== listener)
    }
  },
  themeWindowFill: () => null,
}))
vi.mock('./theme-notes', () => ({ publishThemeNotes: mocks.publish }))
vi.mock('#lib/utils/timing.js', () => ({ waitForNextPaint: () => Promise.resolve('painted') }))

/** The palette the stub "resolves" each token to, as the engine would serialize it. */
type Palette = Record<string, string>

const goodPalette: Palette = {
  '--color-pane-bg': 'rgb(255, 255, 255)',
  '--color-pane-fg': 'rgb(0, 0, 0)',
  '--color-pane-text-muted': 'rgb(90, 90, 90)',
  '--color-cursor-active': 'rgba(0, 0, 255, 0.2)',
  '--color-cursor-inactive': 'rgba(0, 0, 0, 0.08)',
  '--color-cursor-fg': 'rgb(0, 0, 0)',
  '--color-selection-bg': 'rgba(0, 0, 0, 0.05)',
  '--color-selection-fg-primary': 'rgb(180, 0, 0)',
  '--color-selection-fg-cursor': 'rgb(160, 0, 0)',
  '--color-selection-fg-cursor-unfocused': 'rgb(170, 0, 0)',
  '--color-page-bg': 'rgb(250, 250, 250)',
  '--color-error-bg': 'color(srgb 1 0.95 0.95)',
  '--color-error-text': 'rgb(170, 20, 20)',
  '--color-control-border': 'rgb(120, 120, 120)',
}

/**
 * A stand-in for `getComputedStyle` that knows just enough of the cascade the probe leans on:
 * the pane's own background, the row state rules of `app-file-list.css`, and inline `var()`s.
 */
function stubStyles(
  palette: Palette,
  paneBg: (pane: Element) => string = () => palette['--color-pane-bg'],
): StyleSource {
  const resolve = (value: string): string => {
    const token = /^var\((--[a-z0-9-]+)\)$/.exec(value.trim())?.[1]
    return token ? palette[token] : value
  }
  /** The cascade's background: the pane's, the page's, or a row state rule's; transparent otherwise. */
  const ruleBackground = (el: Element, focused: boolean): string => {
    if (el.classList.contains('file-pane')) return paneBg(el)
    if (el.classList.contains('page-wrapper')) return palette['--color-page-bg']
    if (!el.classList.contains('file-entry')) return 'rgba(0, 0, 0, 0)'
    if (el.classList.contains('is-under-cursor')) {
      return palette[focused ? '--color-cursor-active' : '--color-cursor-inactive']
    }
    return el.classList.contains('is-selected') ? palette['--color-selection-bg'] : 'rgba(0, 0, 0, 0)'
  }

  /** The cascade's text color: the cursor's on a focused, unselected cursor row, else the pane's. */
  const ruleColor = (row: Element | null, focused: boolean): string =>
    row?.classList.contains('is-under-cursor') && focused && !row.classList.contains('is-selected')
      ? palette['--color-cursor-fg']
      : palette['--color-pane-fg']

  /** An inline `color`, with `--color-selection-fg` picked per row state as `app-file-list.css` does. */
  const inlineColor = (value: string, row: Element | null, focused: boolean): string => {
    if (value !== 'var(--color-selection-fg)') return resolve(value)
    const cursor = row?.classList.contains('is-under-cursor') ?? false
    if (!cursor) return resolve('var(--color-selection-fg-primary)')
    return resolve(focused ? 'var(--color-selection-fg-cursor)' : 'var(--color-selection-fg-cursor-unfocused)')
  }

  return (el) => {
    const inline = (el as HTMLElement).style
    const row = el.closest('.file-entry')
    const focused = el.closest('.full-list-container')?.classList.contains('is-focused') ?? false
    const inlineFg = inline.getPropertyValue('color')
    const inlineBg = inline.getPropertyValue('background-color')
    const color = inlineFg ? inlineColor(inlineFg, row, focused) : ruleColor(row, focused)
    const backgroundColor = inlineBg ? resolve(inlineBg) : ruleBackground(el, focused)
    const border = inline.getPropertyValue('border-color')
    const borderTopColor = border ? resolve(border) : color
    return { color, backgroundColor, borderTopColor }
  }
}

const white = { r: 255, g: 255, b: 255 }

function mountMainWindow(panes = 2): void {
  document.body.innerHTML = ''
  const page = document.createElement('div')
  page.className = 'page-wrapper'
  for (let i = 0; i < panes; i++) {
    const pane = document.createElement('div')
    pane.className = 'file-pane'
    pane.dataset.side = i === 0 ? 'left' : 'right'
    page.append(pane)
  }
  document.body.append(page)
}

function ratios(measurements: Measurement[]): Record<string, number | null> {
  return Object.fromEntries(measurements.map((m) => [m.pair, m.ratio]))
}

function status(key: string, section: KeyStatus['section'], line: number): KeyStatus {
  return { key, section, outcome: 'applied', at: { line, column: 1 } }
}

function theme(selection: string, statuses: KeyStatus[] = []): ActiveTheme {
  return {
    selection,
    payload: { appearance: 'system', light: null, dark: null, fonts: {}, statuses, problems: [] },
    problems: [],
    accentOverridden: false,
    appearanceOverridden: false,
  }
}

beforeEach(() => {
  mountMainWindow()
  mocks.painted = []
  mocks.current = null
  mocks.publish.mockReset()
  document.documentElement.removeAttribute('data-theme')
})

afterEach(() => {
  document.body.innerHTML = ''
})

describe('measureContrast', () => {
  it('measures every pair on a good palette, and all of them pass', () => {
    const measurements = measureContrast(document, stubStyles(goodPalette), white)
    expect(measurements.map((m) => m.pair)).toEqual(PAIRS.map((p) => p.pair))
    for (const { pair, ratio, minimum } of measurements) {
      expect(ratio, pair).not.toBeNull()
      expect(ratio ?? 0, pair).toBeGreaterThanOrEqual(minimum)
    }
  })

  it('composites the translucent cursor over the real pane background', () => {
    // Cursor text equal to the pane's text on a cursor fill: black over 20% blue on white.
    const measurements = measureContrast(document, stubStyles(goodPalette), white)
    const cursor = ratios(measurements).cursorText ?? 0
    const plain = ratios(measurements).paneText ?? 0
    expect(cursor).toBeLessThan(plain)
    expect(cursor).toBeGreaterThan(10)
  })

  it('finds a faint pair, with the ratio the screen shows', () => {
    const faint = { ...goodPalette, '--color-pane-text-muted': 'rgb(200, 200, 200)' }
    const muted = ratios(measureContrast(document, stubStyles(faint), white)).mutedText ?? 0
    expect(muted).toBeCloseTo(1.67, 1)
  })

  it('takes the worst pane: a tinted pane can fail where the other passes', () => {
    const tinted = (pane: Element) =>
      (pane as HTMLElement).dataset.side === 'right' ? 'rgb(90, 90, 90)' : 'rgb(255, 255, 255)'
    const paneText = ratios(measureContrast(document, stubStyles(goodPalette, tinted), white)).paneText ?? 0
    expect(paneText).toBeLessThan(4.5)
  })

  it('leaves the document exactly as it found it', () => {
    const before = document.body.innerHTML
    measureContrast(document, stubStyles(goodPalette), white)
    expect(document.body.innerHTML).toBe(before)
    expect(document.querySelector(`[${STAND_IN_ATTRIBUTE}]`)).toBeNull()
  })

  it('builds hidden stand-ins out of the shared row classes', () => {
    const seen: string[] = []
    const styles = stubStyles(goodPalette)
    measureContrast(
      document,
      (el) => {
        const root = el.closest(`[${STAND_IN_ATTRIBUTE}]`)
        if (root) {
          expect(root.getAttribute('aria-hidden')).toBe('true')
          expect((root as HTMLElement).style.getPropertyValue('visibility')).toBe('hidden')
          const row = el.closest('.file-entry')
          if (row) seen.push(`${root.className} > ${row.className}`)
        }
        return styles(el)
      },
      white,
    )
    expect(seen).toContain('full-list-container > file-entry is-selected is-under-cursor')
    expect(seen).toContain('full-list-container is-focused > file-entry is-under-cursor')
  })

  it('leaves a row pair unmeasured, never passed, when no pane exists', () => {
    mountMainWindow(0)
    const measured = ratios(measureContrast(document, stubStyles(goodPalette), white))
    expect(measured.paneText).toBeNull()
    expect(measured.selectionCursorText).toBeNull()
    expect(measured.errorText).not.toBeNull()
    expect(measured.controlBorder).not.toBeNull()
  })

  it("leaves a pair unmeasured when a color doesn't read", () => {
    const wide = { ...goodPalette, '--color-pane-text-muted': 'color(display-p3 0.2 0.2 0.2)' }
    expect(ratios(measureContrast(document, stubStyles(wide), white)).mutedText).toBeNull()
  })
})

describe('contrastProblems', () => {
  const failing: Measurement[] = [
    { pair: 'paneText', minimum: 4.5, ratio: 7 },
    { pair: 'mutedText', minimum: 4.5, ratio: 3.21 },
    { pair: 'controlBorder', minimum: 3, ratio: null },
  ]

  it('lists each pair under its target with the keys that feed it, from the key table', () => {
    const problems = contrastProblems(theme('file:ocean.toml'), failing, 'light')
    expect(problems).toEqual([
      {
        at: null,
        kind: {
          type: 'lowContrast',
          pair: 'mutedText',
          ratio: 3.21,
          minimum: 4.5,
          keys: ['text-muted', 'pane-text', 'pane-background'],
        },
      },
    ])
  })

  it("points at the line of the first key the author set, the painting mode's section first", () => {
    const statuses = [
      status('pane-background', 'top', 3),
      status('text-muted', 'top', 4),
      status('text-muted', 'dark', 9),
    ]
    expect(contrastProblems(theme('file:ocean.toml', statuses), failing, 'dark')[0].at).toEqual({ line: 9, column: 1 })
    expect(contrastProblems(theme('file:ocean.toml', statuses), failing, 'light')[0].at).toEqual({ line: 4, column: 1 })
  })

  it('skips a key whose value failed: its line holds nothing that paints', () => {
    const statuses: KeyStatus[] = [
      { key: 'text-muted', section: 'top', outcome: 'failed', at: { line: 2, column: 1 } },
      status('pane-background', 'top', 5),
    ]
    expect(contrastProblems(theme('file:ocean.toml', statuses), failing, 'light')[0].at).toEqual({ line: 5, column: 1 })
  })

  it("gives a built-in no line: its file isn't the author's", () => {
    const statuses = [status('text-muted', 'top', 4)]
    expect(contrastProblems(theme('retro-blue', statuses), failing, 'dark')[0].at).toBeNull()
  })

  it('never names an empty key list: every pair is fed by a public key', () => {
    for (const { pair, tokens } of PAIRS) {
      expect(keysFeeding(tokens).length, pair).toBeGreaterThan(0)
    }
  })
})

describe('initThemeContrastProbe', () => {
  async function flush(): Promise<void> {
    for (let i = 0; i < 5; i++) await new Promise((resolve) => setTimeout(resolve, 0))
  }

  function paint(): void {
    for (const listener of mocks.painted) listener()
  }

  it('clears the list when nothing paints (the house look, forced colors)', async () => {
    mocks.current = theme('cmdr')
    const stop = initThemeContrastProbe()
    await flush()
    expect(mocks.publish).toHaveBeenCalledWith('cmdr', 'contrast', [])
    stop()
  })

  it('probes once per paint, after it, and drops a probe a newer paint overtook', async () => {
    const stop = initThemeContrastProbe()
    mocks.current = theme('file:ocean.toml')
    document.documentElement.setAttribute('data-theme', 'light')
    paint()
    paint()
    await flush()
    expect(mocks.publish).toHaveBeenCalledTimes(1)
    expect(mocks.publish.mock.calls[0][0]).toBe('file:ocean.toml')
    expect(mocks.publish.mock.calls[0][1]).toBe('contrast')
    stop()
  })

  it('waits for the panes when the theme paints before they mount', async () => {
    mountMainWindow(0)
    document.body.innerHTML = ''
    const stop = initThemeContrastProbe()
    mocks.current = theme('file:ocean.toml')
    document.documentElement.setAttribute('data-theme', 'dark')
    paint()
    await flush()
    expect(mocks.publish).not.toHaveBeenCalled()
    mountMainWindow()
    await flush()
    expect(mocks.publish).toHaveBeenCalledTimes(1)
    stop()
  })

  it('stops cleanly: no probe after the teardown', async () => {
    const stop = initThemeContrastProbe()
    mocks.current = theme('file:ocean.toml')
    document.documentElement.setAttribute('data-theme', 'light')
    paint()
    stop()
    await flush()
    expect(mocks.publish).not.toHaveBeenCalled()
  })
})
