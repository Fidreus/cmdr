/**
 * The last applied theme in `localStorage`, so no window paints a frame of house colors or house
 * fonts: the ES5 preboot in `src/app.html` paints it before the bundle loads, and window openers
 * take their creation fill from the same answer. The payload from Rust is the truth; this only
 * avoids a flash, and a stale copy is corrected within one IPC round-trip.
 *
 * ❗ The shape is read by the preboot too. Change it → bump `THEME_CACHE_KEY`'s version, here and
 * in `src/app.html` (`scripts/app-theme-preboot.test.ts` holds the two together).
 */

import type { Appearance, ModePayload, ThemePayload } from '#lib/ipc/bindings.js'
import { getAppLogger } from '#lib/logging/logger.js'
import { CANONICAL_COLOR, THEME_INPUT_NAME, isFontProperty, themeFontProperties, type ThemeModes } from './theme-values'

const log = getAppLogger('theme')

/** Versioned, so a shape change can't feed an old preboot a new shape. */
export const THEME_CACHE_KEY = 'cmdr.theme.v2'

/** One mode as cached: what the preboot writes and the native fill an opener takes. */
export interface CachedMode {
  inputs: Record<string, string>
  windowFill: string
}

export interface ThemeCache extends ThemeModes<CachedMode> {
  /**
   * The font tokens the theme writes, as inline properties (`--font-pane` → `"Menlo", monospace`,
   * `--font-size-pane` → `0.875rem`). Fonts are top level only, so they're cached once, and they
   * paint only with a mode, like the colors.
   */
  fonts: Record<string, string>
}

/**
 * Stores what paints: `payload`'s two modes, its fonts, and its EFFECTIVE `appearance` (`system`
 * when a managed policy overrides a forcing one, since the policy's `theme.mode` then picks the
 * scheme). `null` (the house look) clears it. Only the main window calls this.
 */
export function writeThemeCache(payload: ThemePayload | null, appearanceOverridden: boolean): void {
  try {
    if (payload === null) {
      globalThis.localStorage.removeItem(THEME_CACHE_KEY)
      return
    }
    const cache: ThemeCache = {
      appearance: appearanceOverridden ? 'system' : payload.appearance,
      light: payload.light ? cachedMode(payload.light) : null,
      dark: payload.dark ? cachedMode(payload.dark) : null,
      fonts: Object.fromEntries(themeFontProperties(payload.fonts)),
    }
    globalThis.localStorage.setItem(THEME_CACHE_KEY, JSON.stringify(cache))
  } catch (error) {
    // A full or refused store costs a flash on the next launch, nothing more.
    log.debug("Couldn't cache the theme: {error}", { error })
  }
}

/** The cached theme, or `null` when there's none or it doesn't read as one. */
export function readThemeCache(): ThemeCache | null {
  try {
    const raw = globalThis.localStorage.getItem(THEME_CACHE_KEY)
    if (raw === null) return null
    const parsed: unknown = JSON.parse(raw)
    return isThemeCache(parsed) ? parsed : null
  } catch {
    return null
  }
}

function cachedMode(mode: ModePayload): CachedMode {
  return { inputs: { ...mode.inputs }, windowFill: mode.windowFill }
}

const APPEARANCES: readonly Appearance[] = ['light', 'dark', 'system']

function isThemeCache(value: unknown): value is ThemeCache {
  if (typeof value !== 'object' || value === null) return false
  const cache = value as Record<string, unknown>
  return (
    APPEARANCES.includes(cache.appearance as Appearance) &&
    (cache.light === null || isCachedMode(cache.light)) &&
    (cache.dark === null || isCachedMode(cache.dark)) &&
    isCachedFonts(cache.fonts)
  )
}

function isCachedMode(value: unknown): value is CachedMode {
  if (typeof value !== 'object' || value === null) return false
  const mode = value as Record<string, unknown>
  if (typeof mode.windowFill !== 'string' || !CANONICAL_COLOR.test(mode.windowFill)) return false
  if (typeof mode.inputs !== 'object' || mode.inputs === null) return false
  return Object.entries(mode.inputs).every(
    ([name, color]) => THEME_INPUT_NAME.test(name) && typeof color === 'string' && CANONICAL_COLOR.test(color),
  )
}

function isCachedFonts(value: unknown): value is Record<string, string> {
  if (typeof value !== 'object' || value === null) return false
  return Object.entries(value).every(([name, font]) => isFontProperty(name, font))
}
