import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ActiveTheme, ModePayload, ThemePayload, ThemeSupport } from '#lib/ipc/bindings.js'

// `vi.mock` is hoisted above the imports, so its factories reach these only through `vi.hoisted`.
interface MockState {
  label: string
  colorMix: boolean
  first: ActiveTheme
  changed?: (event: { theme: ActiveTheme }) => void
  supports: ThemeSupport[]
  reads: number
}
const state = vi.hoisted((): MockState => ({
  label: 'main',
  colorMix: true,
  first: {
    selection: 'cmdr',
    payload: null,
    problems: [],
    accentOverridden: false,
    appearanceOverridden: false,
  },
  supports: [],
  reads: 0,
}))

vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: state.label }) }))
vi.mock('#lib/utils/webkit-compat.js', () => ({
  get hasColorMix() {
    return state.colorMix
  },
}))
vi.mock('#lib/tauri-commands/index.js', () => ({
  getActiveTheme: () => {
    state.reads++
    return Promise.resolve(state.first)
  },
  onCmdrThemeChanged: (handler: (event: { theme: ActiveTheme }) => void) => {
    state.changed = handler
    return Promise.resolve(() => {})
  },
  setThemeSupport: (support: ThemeSupport) => {
    state.supports.push(support)
    return Promise.resolve()
  },
}))

import {
  initTheme,
  onThemePainted,
  paintsDarkNow,
  stopTheme,
  themeAccent,
  themeFieldColors,
  themeForcedAppearance,
  themeWindowFill,
} from './theme'
import { THEME_CACHE_KEY, readThemeCache } from './theme-cache'

const root = document.documentElement

function mode(inputs: Record<string, string>, windowFill = '#ffffffff', systemAccent = false): ModePayload {
  return { inputs, systemAccent, windowFill }
}

function payload(overrides: Partial<ThemePayload> = {}): ThemePayload {
  return {
    appearance: 'system',
    light: mode({ background: '#ffffffff', text: '#262626ff', accent: '#4b8fe0ff' }),
    dark: mode({ background: '#1e1e1eff', text: '#ddddddff' }, '#1e1e1eff'),
    fonts: {},
    statuses: [],
    problems: [],
    ...overrides,
  }
}

/** Every font key, as Rust's payload spells them (by key, numbers in decimal). */
const FONTS = {
  font: 'serif',
  'pane-font': '"SF Mono", "Menlo", monospace',
  'pane-font-size': '14',
  'pane-font-weight': '500',
  'mono-font': '"Menlo", monospace',
}

function theme(p: ThemePayload | null, overrides: Partial<ActiveTheme> = {}): ActiveTheme {
  return {
    selection: p ? 'file:blue.toml' : 'cmdr',
    payload: p,
    problems: [],
    accentOverridden: false,
    appearanceOverridden: false,
    ...overrides,
  }
}

/** A `matchMedia` whose two queries the test flips, firing the module's listeners. */
const media = { dark: false, forced: false }
const mediaListeners = new Map<string, () => void>()

function flip(query: 'dark' | 'forced', on: boolean): void {
  media[query] = on
  mediaListeners.get(query)?.()
}

function stubMatchMedia(): void {
  vi.stubGlobal(
    'matchMedia',
    vi.fn((query: string) => {
      const key = query.includes('forced-colors') ? 'forced' : 'dark'
      return {
        get matches() {
          return media[key]
        },
        addEventListener: (_: string, listener: () => void) => mediaListeners.set(key, listener),
        removeEventListener: () => mediaListeners.delete(key),
      }
    }),
  )
}

/** Inits the module and lets the first read land. */
async function start(first: ActiveTheme): Promise<void> {
  state.first = first
  initTheme()
  await vi.waitFor(() => {
    expect(state.reads).toBe(1)
  })
  await Promise.resolve()
}

function inline(): Record<string, string> {
  const props: Record<string, string> = {}
  for (let i = 0; i < root.style.length; i++) {
    const name = root.style.item(i)
    props[name] = root.style.getPropertyValue(name)
  }
  return props
}

beforeEach(() => {
  state.label = 'main'
  state.colorMix = true
  state.supports = []
  state.reads = 0
  state.changed = undefined
  media.dark = false
  media.forced = false
  mediaListeners.clear()
  stubMatchMedia()
  vi.stubGlobal('requestAnimationFrame', (callback: () => void) => {
    callback()
    return 0
  })
  globalThis.localStorage.removeItem(THEME_CACHE_KEY)
})

const undos: (() => void)[] = []

afterEach(() => {
  for (const undo of undos.splice(0)) undo()
  stopTheme()
  root.removeAttribute('style')
  root.removeAttribute('data-theme')
  root.removeAttribute('class')
  vi.unstubAllGlobals()
})

describe('applying', () => {
  it('writes the mode that paints as `--theme-*` and sets `data-theme`', async () => {
    await start(theme(payload()))
    expect(root.getAttribute('data-theme')).toBe('light')
    expect(inline()).toEqual({
      '--theme-background': '#ffffffff',
      '--theme-text': '#262626ff',
      '--theme-accent': '#4b8fe0ff',
    })
  })

  it('writes nothing but `--theme-*` inputs and font tokens inline (a semantic color there would beat every variant block)', async () => {
    await start(theme(payload({ fonts: FONTS })))
    flip('dark', true)
    state.changed?.({ theme: theme(payload({ appearance: 'light', fonts: FONTS })) })
    expect(Object.keys(inline()).length).toBeGreaterThan(0)
    for (const name of Object.keys(inline())) expect(name).toMatch(/^--theme-[a-z0-9-]+$|^--font-[a-z-]+$/)
  })

  it("writes the theme's fonts through the key table: stacks as is, the size in rem, the weight bare", async () => {
    await start(theme(payload({ fonts: FONTS })))
    expect(inline()).toMatchObject({
      '--font-system': 'serif',
      '--font-pane': '"SF Mono", "Menlo", monospace',
      '--font-size-pane': '0.875rem',
      '--font-weight-pane': '500',
      '--font-mono': '"Menlo", monospace',
    })
  })

  it('drops a font value outside the grammar or its range and keeps the rest', async () => {
    const fonts = {
      'pane-font': 'url(x), monospace',
      font: '"Menlo"; } body {',
      'pane-font-size': '40',
      'pane-font-weight': '1000',
      'mono-font': '"Menlo", monospace',
    }
    await start(theme(payload({ fonts })))
    const written = Object.keys(inline()).filter((name) => name.startsWith('--font-'))
    expect(written).toEqual(['--font-mono'])
  })

  it('clears fonts the next theme leaves out, and paints none in a mode the theme lacks', async () => {
    await start(theme(payload({ fonts: FONTS, dark: null })))
    state.changed?.({ theme: theme(payload({ fonts: { 'pane-font': 'monospace' }, dark: null })) })
    expect(Object.keys(inline()).filter((name) => name.startsWith('--font-'))).toEqual(['--font-pane'])
    flip('dark', true)
    expect(inline()).toEqual({})
  })

  it('leaves font tokens it never writes alone (the text size owns `--font-scale`)', async () => {
    root.style.setProperty('--font-scale', '1.2')
    await start(theme(payload({ fonts: FONTS })))
    state.changed?.({ theme: theme(null) })
    expect(inline()).toEqual({ '--font-scale': '1.2' })
  })

  it('re-picks the mode on a scheme flip with no IPC', async () => {
    await start(theme(payload()))
    flip('dark', true)
    expect(root.getAttribute('data-theme')).toBe('dark')
    expect(inline()['--theme-background']).toBe('#1e1e1eff')
    expect(inline()['--theme-accent']).toBeUndefined()
    expect(state.reads).toBe(1)
  })

  it('lets a forcing `appearance` pick the mode, whatever `prefers-color-scheme` says', async () => {
    media.dark = true
    await start(theme(payload({ appearance: 'light' })))
    expect(root.getAttribute('data-theme')).toBe('light')
    flip('dark', false)
    flip('dark', true)
    expect(inline()['--theme-background']).toBe('#ffffffff')
  })

  it('follows the scheme when a managed policy overrides the forcing `appearance`', async () => {
    media.dark = true
    await start(theme(payload({ appearance: 'light' }), { appearanceOverridden: true }))
    expect(root.getAttribute('data-theme')).toBe('dark')
  })

  it('treats a one-mode theme in its missing mode as no theme', async () => {
    await start(theme(payload({ dark: null })))
    expect(root.getAttribute('data-theme')).toBe('light')
    flip('dark', true)
    expect(root.hasAttribute('data-theme')).toBe(false)
    expect(inline()).toEqual({})
    expect(themeAccent()).toBeNull()
    expect(themeWindowFill()).toBeNull()
  })

  it('clears everything it wrote when the house look comes back', async () => {
    await start(theme(payload()))
    state.changed?.({ theme: theme(null) })
    expect(root.hasAttribute('data-theme')).toBe(false)
    expect(inline()).toEqual({})
  })

  it('replaces what the preboot painted, leaving no stale input behind', async () => {
    root.style.setProperty('--theme-stale', '#000000ff')
    root.setAttribute('data-theme', 'light')
    await start(theme(payload()))
    expect(inline()['--theme-stale']).toBeUndefined()
  })

  it('drops a value outside the grammar (`url(`, `;`) and keeps the rest', async () => {
    const tampered = payload({
      light: mode({ background: 'url(x)', text: '#000000ff; } body {', border: '#ddddddff', 'bad;name': '#000000ff' }),
    })
    await start(theme(tampered))
    expect(inline()).toEqual({ '--theme-border': '#ddddddff' })
  })

  it('lets the first event win over a slower first read', async () => {
    state.first = theme(payload())
    initTheme()
    state.changed?.({ theme: theme(null) })
    await vi.waitFor(() => {
      expect(state.reads).toBe(1)
    })
    await Promise.resolve()
    expect(root.hasAttribute('data-theme')).toBe(false)
  })

  it('suppresses transitions while it writes, and lifts it after', async () => {
    const seen: boolean[] = []
    undos.push(onThemePainted(() => seen.push(root.hasAttribute('data-theme-switching'))))
    let frame: (() => void) | undefined
    vi.stubGlobal('requestAnimationFrame', (callback: () => void) => {
      frame = callback
      return 0
    })
    await start(theme(payload()))
    expect(seen).toEqual([true])
    frame?.()
    expect(root.hasAttribute('data-theme-switching')).toBe(false)
  })
})

describe('turned off', () => {
  it('drops the theme live while forced colors are on, and brings it back after', async () => {
    await start(theme(payload()))
    flip('forced', true)
    expect(root.hasAttribute('data-theme')).toBe(false)
    expect(inline()).toEqual({})
    flip('forced', false)
    expect(root.getAttribute('data-theme')).toBe('light')
  })

  it('applies nothing below Safari 16.4', async () => {
    state.colorMix = false
    await start(theme(payload()))
    expect(root.hasAttribute('data-theme')).toBe(false)
    expect(inline()).toEqual({})
    expect(themeWindowFill()).toBeNull()
  })
})

describe('reporting support to Rust', () => {
  it('reports from the main window, and again whenever forced colors toggle', async () => {
    await start(theme(null))
    flip('forced', true)
    expect(state.supports).toEqual([
      { colorMix: true, forcedColors: false },
      { colorMix: true, forcedColors: true },
    ])
  })

  it('reports no `color-mix()` below Safari 16.4, so Rust never starts the watcher', async () => {
    state.colorMix = false
    await start(theme(null))
    expect(state.supports).toEqual([{ colorMix: false, forcedColors: false }])
  })

  it('stays quiet in every other window', async () => {
    state.label = 'viewer-1'
    await start(theme(payload()))
    flip('forced', true)
    expect(state.supports).toEqual([])
  })
})

describe('the cache', () => {
  it('is written by the main window on every apply', async () => {
    await start(theme(payload({ appearance: 'dark' })))
    expect(readThemeCache()?.appearance).toBe('dark')
    expect(readThemeCache()?.light?.inputs.text).toBe('#262626ff')
  })

  it('carries the fonts once, as the inline properties the preboot writes', async () => {
    await start(theme(payload({ fonts: FONTS })))
    expect(readThemeCache()?.fonts).toMatchObject({ '--font-pane': FONTS['pane-font'], '--font-size-pane': '0.875rem' })
  })

  it('stores `system` when a policy overrides the forcing appearance', async () => {
    await start(theme(payload({ appearance: 'dark' }), { appearanceOverridden: true }))
    expect(readThemeCache()?.appearance).toBe('system')
  })

  it('is never written by another window', async () => {
    state.label = 'settings'
    await start(theme(payload()))
    expect(readThemeCache()).toBeNull()
  })

  it('stays intact under forced colors, which only stop applying it', async () => {
    await start(theme(payload()))
    flip('forced', true)
    state.changed?.({ theme: theme(payload()) })
    expect(readThemeCache()).not.toBeNull()
  })

  it('is cleared when the house look is selected', async () => {
    await start(theme(payload()))
    state.changed?.({ theme: theme(null) })
    expect(readThemeCache()).toBeNull()
  })

  it("gives an opener its fill before Rust's first answer", () => {
    globalThis.localStorage.setItem(
      THEME_CACHE_KEY,
      JSON.stringify({ appearance: 'system', light: { inputs: {}, windowFill: '#0000aaff' }, dark: null, fonts: {} }),
    )
    expect(themeWindowFill()).toEqual([0, 0, 170, 255])
  })
})

describe('what other modules read', () => {
  it("names the theme's accent, its `system` accent, or none under a policy pin", async () => {
    await start(theme(payload()))
    expect(themeAccent()).toEqual({ kind: 'color', hex: '#4b8fe0' })
    state.changed?.({
      theme: theme(payload({ light: mode({ background: '#ffffffff', text: '#000000ff' }, '#ffffffff', true) })),
    })
    expect(themeAccent()).toEqual({ kind: 'system' })
    state.changed?.({ theme: theme(payload(), { accentOverridden: true }) })
    expect(themeAccent()).toBeNull()
  })

  it('forces the app appearance only for a painting forcing theme without a policy pin', async () => {
    await start(theme(payload({ appearance: 'dark' })))
    expect(themeForcedAppearance()).toBe('dark')
    expect(paintsDarkNow()).toBe(true)
    state.changed?.({ theme: theme(payload({ appearance: 'dark' }), { appearanceOverridden: true }) })
    expect(themeForcedAppearance()).toBeNull()
    state.changed?.({ theme: theme(payload({ appearance: 'dark', dark: null })) })
    expect(themeForcedAppearance()).toBeNull()
    state.changed?.({ theme: theme(payload({ appearance: 'system' })) })
    expect(themeForcedAppearance()).toBeNull()
  })

  it('gives the field colors as concrete `#rrggbb` under a theme, none under the house look', async () => {
    await start(theme(payload()))
    expect(themeFieldColors()).toEqual({ field: '#ffffff', text: '#262626' })
    state.changed?.({ theme: theme(null) })
    expect(themeFieldColors()).toBeNull()
  })

  it("takes the field selection's ink from completion's pick when the payload carries one", async () => {
    // Retro blue's cyan text leaves no fill between it and the blue field; completion picks black.
    const light = mode({ background: '#0000aaff', text: '#55ffffff', 'field-selection-text': '#000000ff' })
    await start(theme(payload({ light })))
    expect(themeFieldColors()).toEqual({ field: '#0000aa', text: '#000000' })
  })

  it("gives an opener the painting mode's opaque fill", async () => {
    await start(theme(payload()))
    flip('dark', true)
    expect(themeWindowFill()).toEqual([30, 30, 30, 255])
  })

  it('calls painted listeners after the writes, so a computed read sees the new theme', async () => {
    const seen: string[] = []
    undos.push(onThemePainted(() => seen.push(root.style.getPropertyValue('--theme-background'))))
    await start(theme(payload()))
    flip('dark', true)
    expect(seen).toEqual(['#ffffffff', '#1e1e1eff'])
  })
})
