/**
 * Applies the custom theme in this window: writes the payload's inputs as `--theme-*` inline on
 * `:root` and sets `data-theme`, so `app-theme.css`'s formulas take over from the house look.
 * Rust is the one source of the theme (`get_active_theme`, then `cmdr-theme-changed`); this module
 * only paints it, re-picks the mode on a scheme flip with no IPC, and drops it while forced colors
 * are on or the webview lacks `color-mix(in oklch)`.
 *
 * ❗ It writes ONLY `--theme-*` inputs, the font tokens the key table names (`--font-pane`, …),
 * and `data-theme`: a semantic color token written inline would beat every variant block in the
 * cascade. The font tokens are the exception by design: a theme's font beats every look's.
 *
 * Every window runs it (the root layout calls `initTheme`); the main window alone reports support
 * to Rust and writes the cache the preboot reads. Others read the module's answers:
 * `accent-color.ts` (accent, scheme, field colors), the appearance applier, and window openers.
 */

import type { UnlistenFn } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import type { ActiveTheme, Appearance, ModePayload } from '#lib/ipc/bindings.js'
import { getActiveTheme, onCmdrThemeChanged, setThemeSupport } from '#lib/tauri-commands/index.js'
import { getAppLogger } from '#lib/logging/logger.js'
import { hasColorMix } from '#lib/utils/webkit-compat.js'
import { readThemeCache, writeThemeCache } from './theme-cache'
import {
  THEME_FONT_TOKENS,
  opaqueFill,
  paintsDark,
  pickMode,
  themeFontProperties,
  themeProperties,
} from './theme-values'

const log = getAppLogger('theme')

/** On `:root` for the length of one apply: no transition animates a theme switch (`app-utilities.css`). */
const THEME_SWITCHING_ATTRIBUTE = 'data-theme-switching'

const THEME_PREFIX = '--theme-'

/** What `accent-color.ts` takes as its first source: the theme's own color, or the OS accent whatever the setting says. */
export type ThemeAccent = { kind: 'color'; hex: string } | { kind: 'system' }

/** The `#rrggbb` pair a text selection in a field sits between. */
export interface ThemeFieldColors {
  field: string
  text: string
}

let active: ActiveTheme | null = null
let mainWindow = false
let schemeQuery: MediaQueryList | undefined
let forcedQuery: MediaQueryList | undefined
let unlistenChanged: UnlistenFn | undefined
let stopped = true
const paintedListeners = new Set<() => void>()
const adoptedListeners = new Set<(theme: ActiveTheme) => void>()

function prefersDark(): boolean {
  return (schemeQuery ?? matchQuery('(prefers-color-scheme: dark)'))?.matches === true
}

function forcedColors(): boolean {
  return (forcedQuery ?? matchQuery('(forced-colors: active)'))?.matches === true
}

function matchQuery(query: string): MediaQueryList | undefined {
  return typeof window !== 'undefined' && typeof window.matchMedia === 'function' ? window.matchMedia(query) : undefined
}

/** The effective appearance: a managed policy that pins `theme.mode` takes the scheme away from the theme. */
function effectiveAppearance(theme: ActiveTheme): Appearance {
  return theme.appearanceOverridden || !theme.payload ? 'system' : theme.payload.appearance
}

/** The mode that paints in this window now, or `null` for the house look (also below 16.4 and under forced colors). */
function paintingMode(): ModePayload | null {
  if (!active?.payload || !hasColorMix || forcedColors()) return null
  return pickMode({ ...active.payload, appearance: effectiveAppearance(active) }, prefersDark())
}

/** The theme properties the last paint wrote inline that the next one doesn't write. */
function staleThemeProperties(root: HTMLElement, next: Map<string, string>): string[] {
  const stale: string[] = []
  for (let i = 0; i < root.style.length; i++) {
    const name = root.style.item(i)
    if ((name.startsWith(THEME_PREFIX) || THEME_FONT_TOKENS.has(name)) && !next.has(name)) stale.push(name)
  }
  return stale
}

/**
 * Paints the current answer in ONE synchronous pass: every write first, with no style read in
 * between, then one computed-style read that settles them with transitions off, then the
 * listeners (the accent recompute reads computed styles, so it must come after).
 */
function paint(): void {
  const root = document.documentElement
  const mode = paintingMode()
  // Fonts are top level, but they paint only with a mode: no mode is no theme, fonts included.
  const fonts = mode && active?.payload ? themeFontProperties(active.payload.fonts) : []
  const next = new Map(mode ? [...themeProperties(mode.inputs), ...fonts] : [])
  const stale = staleThemeProperties(root, next)

  root.setAttribute(THEME_SWITCHING_ATTRIBUTE, '')
  for (const name of stale) root.style.removeProperty(name)
  for (const [name, value] of next) root.style.setProperty(name, value)
  if (active && mode && next.size > 0) {
    root.setAttribute('data-theme', paintsDark(effectiveAppearance(active), prefersDark()) ? 'dark' : 'light')
  } else {
    root.removeAttribute('data-theme')
  }

  // Settle the new values while transitions are off, then let them back on after this frame.
  settleStyles(root)
  requestAnimationFrame(() => {
    root.removeAttribute(THEME_SWITCHING_ATTRIBUTE)
  })

  for (const listener of paintedListeners) listener()
}

/** Forces a style recalc, so the writes before it take effect now rather than at the next frame. */
function settleStyles(root: HTMLElement): string {
  return getComputedStyle(root).color
}

function adopt(theme: ActiveTheme): void {
  active = theme
  if (mainWindow) writeThemeCache(theme.payload, theme.appearanceOverridden)
  paint()
  for (const listener of adoptedListeners) listener(theme)
}

function reportSupport(): void {
  if (!mainWindow) return
  const support = { colorMix: hasColorMix, forcedColors: forcedColors() }
  setThemeSupport(support).catch((error: unknown) => {
    log.warn("Couldn't report theme support: {error}", { error })
  })
}

function onSchemeChange(): void {
  paint()
}

function onForcedColorsChange(): void {
  reportSupport()
  paint()
}

/**
 * Starts painting the theme in this window and following it. Call once per window (the root
 * layout does). Returns the teardown.
 */
export function initTheme(): () => void {
  stopped = false
  try {
    mainWindow = getCurrentWindow().label === 'main'
  } catch {
    mainWindow = false // Not in a Tauri window (tests, the demo's frames).
  }
  schemeQuery = matchQuery('(prefers-color-scheme: dark)')
  forcedQuery = matchQuery('(forced-colors: active)')
  schemeQuery?.addEventListener('change', onSchemeChange)
  forcedQuery?.addEventListener('change', onForcedColorsChange)
  reportSupport()

  // An event that lands before the first read's answer is newer than it, so it wins.
  let heard = false
  onCmdrThemeChanged(({ theme }) => {
    heard = true
    adopt(theme)
  })
    .then((unlisten) => {
      if (stopped) unlisten()
      else unlistenChanged = unlisten
    })
    .catch((error: unknown) => {
      log.warn("Couldn't follow theme changes: {error}", { error })
    })
  getActiveTheme()
    .then((theme) => {
      if (!heard && !stopped) adopt(theme)
    })
    .catch((error: unknown) => {
      log.warn("Couldn't read the active theme: {error}", { error })
    })

  return stopTheme
}

/** Stops following the theme. What's painted stays painted. */
export function stopTheme(): void {
  stopped = true
  schemeQuery?.removeEventListener('change', onSchemeChange)
  forcedQuery?.removeEventListener('change', onForcedColorsChange)
  unlistenChanged?.()
  unlistenChanged = undefined
  schemeQuery = undefined
  forcedQuery = undefined
  active = null
}

/** Calls `listener` after every paint: the first apply, every change, scheme flip, and forced-colors toggle. */
export function onThemePainted(listener: () => void): () => void {
  paintedListeners.add(listener)
  return () => {
    paintedListeners.delete(listener)
  }
}

/**
 * Calls `listener` with every answer Rust gives this window: the first read and every
 * `cmdr-theme-changed` (a selection, a save, a reload, a policy change), after it painted. Scheme
 * flips and forced-colors toggles don't call it: the theme didn't change.
 */
export function onThemeAdopted(listener: (theme: ActiveTheme) => void): () => void {
  adoptedListeners.add(listener)
  return () => {
    adoptedListeners.delete(listener)
  }
}

/** Rust's latest answer in this window (selection, payload, problems), or `null` before the first one. */
export function currentTheme(): ActiveTheme | null {
  return active
}

/**
 * Whether this window paints dark: the theme's forcing `appearance` while a theme paints, else the
 * scheme. The accent and the openers' fills decide by this, never by `matchMedia` alone.
 */
export function paintsDarkNow(): boolean {
  if (active?.payload && paintingMode() !== null) return paintsDark(effectiveAppearance(active), prefersDark())
  return prefersDark()
}

/** The accent a painting theme sets, unless a managed policy pins `appearance.appColor`. */
export function themeAccent(): ThemeAccent | null {
  const mode = paintingMode()
  if (!mode || active?.accentOverridden === true) return null
  if (mode.systemAccent) return { kind: 'system' }
  const accent = mode.inputs.accent
  return accent ? { kind: 'color', hex: accent.slice(0, 7) } : null
}

/**
 * The appearance a painting theme forces on the app (`light` / `dark`), or `null` to leave it to
 * `theme.mode`: no theme, a `system` one, one with no payload for its forced mode, or a managed
 * policy pinning `theme.mode`.
 */
export function themeForcedAppearance(): 'light' | 'dark' | null {
  if (!active?.payload || paintingMode() === null) return null
  const appearance = effectiveAppearance(active)
  return appearance === 'system' ? null : appearance
}

/**
 * Whether the painting theme decides this setting right now, so writing it changes nothing on
 * screen: `appearance.appColor` while the theme sets `accent`, `theme.mode` while it forces
 * `appearance`. Settings locks those rows with "Set by your theme", and MCP's `set_setting` says
 * so. A managed policy's pin already makes both answers `null` (the policy wins).
 */
export function settingSetByTheme(settingId: string): boolean {
  if (settingId === 'appearance.appColor') return themeAccent() !== null
  if (settingId === 'theme.mode') return themeForcedAppearance() !== null
  return false
}

/**
 * The concrete field and ink colors a text selection sits between under a painting theme, as
 * `#rrggbb`: its `background`, and completion's `field-selection-text` (the theme's `text` where a
 * fill fits between the two, else black or white), which `app-theme.css` paints the selected text in.
 */
export function themeFieldColors(): ThemeFieldColors | null {
  const mode = paintingMode()
  const field = mode?.inputs.background
  const text = mode?.inputs['field-selection-text'] ?? mode?.inputs.text
  return field && text ? { field: field.slice(0, 7), text: text.slice(0, 7) } : null
}

/**
 * The opaque native fill a new window opens with under the painting theme, or `null` for the
 * house look. Before Rust's first answer, the cache stands in (it's what the preboot painted).
 */
export function themeWindowFill(): [number, number, number, number] | null {
  if (!hasColorMix || forcedColors()) return null
  if (active) {
    const mode = paintingMode()
    return mode ? opaqueFill(mode.windowFill) : null
  }
  const cache = readThemeCache()
  const mode = cache ? pickMode(cache, prefersDark()) : null
  return mode ? opaqueFill(mode.windowFill) : null
}
