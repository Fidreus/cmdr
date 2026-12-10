/**
 * Runs the REAL theme preboot out of `src/app.html`: the no-flash proof. With a cached theme, the
 * `--theme-*` inputs and `data-theme` are on the root synchronously, before any module loads,
 * so neither the main window at launch nor a child window as it opens paints a frame of house
 * colors. The ES5 sweep over it lives in `app-boot-guard.test.ts` (every inline script).
 *
 * Globals reach the preboot as FUNCTION PARAMETERS, so a test can take `color-mix()` away from
 * it without taking it away from vitest.
 */
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { shellScript } from './app-shell-scripts.ts'
import { THEME_CACHE_KEY, readThemeCache, writeThemeCache } from '../src/lib/theme/theme-cache.ts'
import {
  CANONICAL_COLOR,
  FONT_NUMBER,
  FONT_STACK,
  FONT_TOKEN,
  THEME_FONT_TOKENS,
  THEME_INPUT_NAME,
  pickMode,
  themeFontProperties,
  themeProperties,
} from '../src/lib/theme/theme-values.ts'
import type { ThemePayload } from '../src/lib/ipc/bindings.ts'

const MARKER = 'cmdr:theme-preboot'

interface Environment {
  /** What `localStorage` holds under the cache key; absent when omitted. */
  cache?: string
  dark?: boolean
  forcedColors?: boolean
  /** `color-mix(in oklch)` support: Safari 16.4. */
  colorMix?: boolean
  /** No `CSS` global at all. */
  noCss?: boolean
  /** `localStorage` throws on read (a refused store). */
  storageThrows?: boolean
}

function runPreboot(env: Environment = {}): void {
  const storage = {
    getItem: (key: string) => {
      if (env.storageThrows) throw new Error('refused')
      return key === THEME_CACHE_KEY ? (env.cache ?? null) : null
    },
  }
  const fakeWindow = {
    localStorage: storage,
    matchMedia: (query: string) => ({
      matches: query.includes('forced-colors')
        ? env.forcedColors === true
        : query.includes('dark') && env.dark === true,
    }),
  }
  const fakeCss = env.noCss ? undefined : { supports: () => env.colorMix !== false }
  // The preboot IS a string of ES5 that ships inside an HTML file, so evaluating it is the
  // only way to test what actually runs.
  // eslint-disable-next-line @typescript-eslint/no-implied-eval
  const run = new Function('window', 'document', 'CSS', shellScript(MARKER)) as (...args: unknown[]) => void
  run(fakeWindow, document, fakeCss)
}

const root = document.documentElement

/** Every `--theme-*` property inline on the root, sorted. */
function themeProps(): [string, string][] {
  const props: [string, string][] = []
  for (let i = 0; i < root.style.length; i++) {
    const name = root.style.item(i)
    if (name.startsWith('--theme-')) props.push([name, root.style.getPropertyValue(name)])
  }
  return props.sort()
}

const LIGHT = { background: '#ffffffff', text: '#262626ff', 'house-bg-tertiary': '#e8e8e8ff' }
const DARK = { background: '#0000aaff', text: '#55ffffff' }

function cacheOf(cache: unknown): string {
  return JSON.stringify(cache)
}

const BOTH = cacheOf({
  appearance: 'system',
  light: { inputs: LIGHT, windowFill: '#ffffffff' },
  dark: { inputs: DARK, windowFill: '#0000aaff' },
})

beforeEach(() => {
  root.removeAttribute('style')
  root.removeAttribute('data-theme')
})

afterEach(() => {
  globalThis.localStorage.removeItem(THEME_CACHE_KEY)
})

describe('with a cached theme', () => {
  it('paints the light mode synchronously, before any module loads', () => {
    runPreboot({ cache: BOTH })
    expect(root.getAttribute('data-theme')).toBe('light')
    expect(themeProps()).toEqual([
      ['--theme-background', '#ffffffff'],
      ['--theme-house-bg-tertiary', '#e8e8e8ff'],
      ['--theme-text', '#262626ff'],
    ])
  })

  it('paints the dark mode in the dark scheme', () => {
    runPreboot({ cache: BOTH, dark: true })
    expect(root.getAttribute('data-theme')).toBe('dark')
    expect(root.style.getPropertyValue('--theme-background')).toBe('#0000aaff')
  })

  it('lets a forcing appearance pick the mode, whatever the scheme says', () => {
    const forced = cacheOf({ appearance: 'dark', light: null, dark: { inputs: DARK, windowFill: '#0000aaff' } })
    runPreboot({ cache: forced, dark: false })
    expect(root.getAttribute('data-theme')).toBe('dark')
    expect(root.style.getPropertyValue('--theme-text')).toBe('#55ffffff')
  })

  it('treats a one-mode theme in its missing mode as no theme', () => {
    const lightOnly = cacheOf({ appearance: 'system', light: { inputs: LIGHT, windowFill: '#ffffffff' }, dark: null })
    runPreboot({ cache: lightOnly, dark: true })
    expect(root.hasAttribute('data-theme')).toBe(false)
    expect(themeProps()).toEqual([])
  })
})

describe('paints nothing', () => {
  const cases: [string, Environment][] = [
    ['with no cache', {}],
    ['below Safari 16.4 (no `color-mix(in oklch)`)', { cache: BOTH, colorMix: false }],
    ['in a webview with no `CSS` global', { cache: BOTH, noCss: true }],
    ['under forced colors', { cache: BOTH, forcedColors: true }],
    ['from a corrupt cache', { cache: '{"appearance": "system", "light": ' }],
    ['from a cache of the wrong shape', { cache: '[1, 2, 3]' }],
    ['from a `null` cache', { cache: 'null' }],
    ['when the store refuses the read', { cache: BOTH, storageThrows: true }],
  ]
  for (const [name, env] of cases) {
    it(name, () => {
      expect(() => {
        runPreboot(env)
      }).not.toThrow()
      expect(root.hasAttribute('data-theme')).toBe(false)
      expect(themeProps()).toEqual([])
    })
  }
})

describe('a tampered cache', () => {
  it('drops every name and value outside the grammar and keeps the rest', () => {
    const malicious = cacheOf({
      appearance: 'system',
      light: {
        inputs: {
          background: 'url(https://example.invalid/x.png)',
          text: '#000000ff; } body { display: none',
          'x; } body {': '#000000ff',
          'Upper-Case': '#000000ff',
          surface: 'red',
          border: '#ddddddff',
          'text-muted': 12,
        },
        windowFill: '#ffffffff',
      },
      dark: null,
    })
    runPreboot({ cache: malicious })
    expect(themeProps()).toEqual([['--theme-border', '#ddddddff']])
    expect(root.getAttribute('data-theme')).toBe('light')
    expect(root.getAttribute('style')).not.toContain('url(')
  })

  it('paints no `data-theme` when nothing passes', () => {
    runPreboot({
      cache: cacheOf({ appearance: 'system', light: { inputs: { text: 'url(x)' }, windowFill: '#fff' }, dark: null }),
    })
    expect(root.hasAttribute('data-theme')).toBe(false)
  })
})

describe('fonts', () => {
  /** Every `--font-*` property inline on the root, sorted. */
  function fontProps(): [string, string][] {
    const props: [string, string][] = []
    for (let i = 0; i < root.style.length; i++) {
      const name = root.style.item(i)
      if (name.startsWith('--font-')) props.push([name, root.style.getPropertyValue(name)])
    }
    return props.sort()
  }

  const FONTS = { '--font-pane': '"SF Mono", "Menlo", monospace', '--font-size-pane': '0.875rem' }

  it('paints the cached fonts with the mode, before any module loads', () => {
    runPreboot({ cache: cacheOf({ ...JSON.parse(BOTH), fonts: FONTS }) })
    expect(fontProps()).toEqual(Object.entries(FONTS).sort())
  })

  it('paints no fonts in a mode the theme lacks', () => {
    const lightOnly = cacheOf({
      appearance: 'system',
      light: { inputs: LIGHT, windowFill: '#ffffffff' },
      dark: null,
      fonts: FONTS,
    })
    runPreboot({ cache: lightOnly, dark: true })
    expect(fontProps()).toEqual([])
  })

  it('drops every font token or value outside the grammar', () => {
    const tampered = cacheOf({
      ...JSON.parse(BOTH),
      fonts: {
        '--font-pane': 'url(https://example.invalid/x.woff), monospace',
        '--font-mono': '"Menlo"; } body { display: none',
        '--font-weight-pane': '700; color: red',
        '--color-bg-primary': '"Menlo"',
        '--font-size-pane': 'calc(1rem)',
        '--font-face': '@font-face',
        '--font-system': 'serif',
      },
    })
    runPreboot({ cache: tampered })
    expect(fontProps()).toEqual([['--font-system', 'serif']])
    expect(root.getAttribute('style')).not.toContain('url(')
  })

  it('drops a font stack whose quotes try to break out', () => {
    const tampered = cacheOf({ ...JSON.parse(BOTH), fonts: { '--font-system': '"a\\" , b", serif' } })
    runPreboot({ cache: tampered })
    expect(fontProps()).toEqual([])
  })

  it("drops a well-formed `--font-*` token the key table doesn't have", () => {
    const forged = cacheOf({
      ...JSON.parse(BOTH),
      fonts: {
        '--font-size-sm': '2rem',
        '--font-family-base': '"Fira Code", monospace',
        '--font-pane-x': 'serif',
        '--font-mono': '"Menlo", monospace',
      },
    })
    runPreboot({ cache: forged })
    expect(fontProps()).toEqual([['--font-mono', '"Menlo", monospace']])
  })
})

describe('the font tokens', () => {
  it("are exactly the key table's, in both the module and the preboot", () => {
    for (const token of THEME_FONT_TOKENS) expect(FONT_TOKEN.test(token)).toBe(true)
    expect(FONT_TOKEN.test('--font-size-sm')).toBe(false)
    expect(FONT_TOKEN.test('--font-pane-x')).toBe(false)
    expect(FONT_TOKEN.test('x--font-pane')).toBe(false)
    // The preboot spells the generated source out; a key-table change fails here with what to paste.
    expect(shellScript(MARKER)).toContain(`var FONT_TOKEN = /${FONT_TOKEN.source}/`)
  })

  it("make the module's cache reader refuse a token outside the key table", () => {
    globalThis.localStorage.setItem(
      THEME_CACHE_KEY,
      cacheOf({ ...JSON.parse(BOTH), fonts: { '--font-mono': '"Menlo", monospace' } }),
    )
    expect(readThemeCache()).not.toBeNull()
    globalThis.localStorage.setItem(
      THEME_CACHE_KEY,
      cacheOf({ ...JSON.parse(BOTH), fonts: { '--font-size-sm': '2rem' } }),
    )
    expect(readThemeCache()).toBeNull()
  })
})

describe('agrees with the theme module it mirrors', () => {
  it('uses the same grammar and cache key', () => {
    const preboot = shellScript(MARKER)
    expect(preboot).toContain(THEME_INPUT_NAME.source)
    expect(preboot).toContain(CANONICAL_COLOR.source)
    expect(preboot).toContain(FONT_TOKEN.source)
    expect(preboot).toContain(FONT_STACK.source)
    expect(preboot).toContain(FONT_NUMBER.source)
    expect(preboot).toContain(`'${THEME_CACHE_KEY}'`)
  })

  it("paints the same fonts the module would from the main window's cache", () => {
    const payload: ThemePayload = {
      appearance: 'system',
      light: { inputs: LIGHT, systemAccent: false, windowFill: '#ffffffff' },
      dark: null,
      fonts: { 'pane-font': '"SF Mono", monospace', 'pane-font-size': '14', 'pane-font-weight': '500', font: 'serif' },
      statuses: [],
      problems: [],
    }
    writeThemeCache(payload, false)
    runPreboot({ cache: globalThis.localStorage.getItem(THEME_CACHE_KEY) ?? undefined })
    const fonts: [string, string][] = []
    for (let i = 0; i < root.style.length; i++) {
      const name = root.style.item(i)
      if (name.startsWith('--font-')) fonts.push([name, root.style.getPropertyValue(name)])
    }
    expect(fonts.sort()).toEqual(themeFontProperties(payload.fonts).sort())
    expect(fonts).toContainEqual(['--font-size-pane', '0.875rem'])
  })

  it("paints exactly what the module would from the main window's cache", () => {
    const payload: ThemePayload = {
      appearance: 'system',
      light: { inputs: LIGHT, systemAccent: false, windowFill: '#ffffffff' },
      dark: { inputs: DARK, systemAccent: false, windowFill: '#0000aaff' },
      fonts: {},
      statuses: [],
      problems: [],
    }
    writeThemeCache(payload, false)
    for (const dark of [false, true]) {
      root.removeAttribute('style')
      runPreboot({ cache: globalThis.localStorage.getItem(THEME_CACHE_KEY) ?? undefined, dark })
      const mode = pickMode(payload, dark)
      expect(themeProps()).toEqual(themeProperties(mode?.inputs ?? {}).sort())
    }
  })

  it('follows the scheme when a managed policy overrides a forcing appearance', () => {
    const payload: ThemePayload = {
      appearance: 'dark',
      light: { inputs: LIGHT, systemAccent: false, windowFill: '#ffffffff' },
      dark: { inputs: DARK, systemAccent: false, windowFill: '#0000aaff' },
      fonts: {},
      statuses: [],
      problems: [],
    }
    writeThemeCache(payload, true)
    runPreboot({ cache: globalThis.localStorage.getItem(THEME_CACHE_KEY) ?? undefined, dark: false })
    expect(root.getAttribute('data-theme')).toBe('light')
  })
})
