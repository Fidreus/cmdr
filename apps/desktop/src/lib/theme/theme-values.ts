/**
 * The pure half of the theme module: which mode of a payload paints, and the narrow grammar a
 * value must pass before it touches CSS. The ES5 preboot in `src/app.html` mirrors both (it can't
 * import), and `scripts/app-theme-preboot.test.ts` holds the two together.
 */

import type { Appearance, ModePayload, ThemePayload } from '#lib/ipc/bindings.js'
import themeKeys from './theme-keys.generated.json'

/** An input's name as the payload spells it (`text-muted`, `house-bg-tertiary`): lowercase kebab, nothing else. */
export const THEME_INPUT_NAME = /^[a-z0-9]+(-[a-z0-9]+)*$/

/** A value as Rust emits it: canonical `#rrggbbaa`. No `url(`, `;`, braces, or anything else gets past this. */
export const CANONICAL_COLOR = /^#[0-9a-f]{8}$/

/**
 * A font stack as Rust re-quotes it (`"SF Mono", "Menlo", monospace`): up to 16 families, each a
 * double-quoted name or a bare lowercase generic, joined by `, `. A name holds no control
 * character and no ASCII punctuation but `-`, `_`, and `.`, so no quote, backslash, `;`, brace,
 * paren (`url(`, `local(`), `@` (`@font-face`), or `/` gets out of its string.
 * ❗ ES5 regex syntax only, written byte for byte the same in the preboot (``` is a backtick).
 */
export const FONT_STACK =
  // eslint-disable-next-line no-control-regex -- the class keeps control characters out of a family name, on purpose
  /^(?:"[^\u0000-\u001f!-,/:-@[-^\u0060{-\u009f]{1,100}"|[a-z]+(?:-[a-z]+)*)(?:, (?:"[^\u0000-\u001f!-,/:-@[-^\u0060{-\u009f]{1,100}"|[a-z]+(?:-[a-z]+)*)){0,15}$/

/** A font size in rem or a weight, the two numbers a theme's font keys become. */
export const FONT_NUMBER = /^(?:\d{1,2}(?:\.\d{1,6})?rem|[1-9]\d{2})$/

/** `1rem` in px at text scale 1: a theme's `pane-font-size` is px, the size tokens are rem so the Text size slider scales them. */
const REM_PX = 16

/** The font keys of the key table, each with the CSS token it writes. */
const FONT_KEYS = themeKeys.keys.filter(
  (key): key is typeof key & { cssToken: string } => key.type === 'font' && typeof key.cssToken === 'string',
)

/** The font keys whose value is a family stack (`font`, `pane-font`, `mono-font`), in key-table order. */
export const THEME_FONT_STACK_KEYS: readonly string[] = FONT_KEYS.filter((key) => key.valueKind === 'fontStack').map(
  (key) => key.key,
)

/** Every token a theme's fonts can write, so a paint can clear the ones the next theme doesn't set. */
export const THEME_FONT_TOKENS: ReadonlySet<string> = new Set(FONT_KEYS.map((key) => key.cssToken))

/**
 * A font token the theme writes, as the cache and the preboot check it: exactly the key table's
 * font tokens, in key-table order, so a stale or forged cache can't set any other `--font-*`
 * (a house size or family token the theme doesn't own). Generated from the key file; the preboot
 * spells the same source out in ES5, pinned by `scripts/app-theme-preboot.test.ts`.
 */
export const FONT_TOKEN = new RegExp(`^(?:${FONT_KEYS.map((key) => key.cssToken).join('|')})$`)

/** Whether a font token and its value may go inline: the narrow grammar the cache and the preboot share. */
export function isFontProperty(name: string, value: unknown): value is string {
  return typeof value === 'string' && FONT_TOKEN.test(name) && (FONT_STACK.test(value) || FONT_NUMBER.test(value))
}

/**
 * The inline properties a theme's fonts write, as `[--font-*, value]` pairs, from the payload's
 * `fonts` (by key) through the key table's tokens. A stack goes as Rust re-quoted it; a size
 * becomes rem, so the Text size slider still scales it; a weight goes as is. Anything outside
 * the grammar or the key's range is dropped, like a bad color.
 */
export function themeFontProperties(fonts: ThemePayload['fonts']): [string, string][] {
  const properties: [string, string][] = []
  for (const key of FONT_KEYS) {
    const raw = fonts[key.key]
    if (typeof raw !== 'string') continue
    const value = key.valueKind === 'fontStack' ? raw : fontNumber(key.cssToken, raw)
    if (value !== null && isFontProperty(key.cssToken, value)) properties.push([key.cssToken, value])
  }
  return properties
}

/** A size token's px as rem (`14` → `0.875rem`), or a weight as is; `null` off the keys' ranges. */
function fontNumber(token: string, raw: string): string | null {
  if (!/^\d{1,3}$/.test(raw)) return null
  const n = Number(raw)
  if (token.startsWith('--font-size-')) return n >= 9 && n <= 24 ? `${String(n / REM_PX)}rem` : null
  return n >= 100 && n <= 900 ? String(n) : null
}

/** The two modes of a theme, by the shape both the payload and the cache share. */
export interface ThemeModes<M> {
  appearance: Appearance
  light: M | null
  dark: M | null
}

/**
 * Whether a theme paints dark: a forcing `appearance` decides by itself (WebKitGTK may not flip
 * `prefers-color-scheme` on `setTheme`), `system` follows the scheme.
 */
export function paintsDark(appearance: Appearance, prefersDark: boolean): boolean {
  if (appearance === 'dark') return true
  if (appearance === 'light') return false
  return prefersDark
}

/** The mode that paints now, or `null` when the theme has none for it: then it's no theme, as with the house look. */
export function pickMode<M>(theme: ThemeModes<M>, prefersDark: boolean): M | null {
  return paintsDark(theme.appearance, prefersDark) ? theme.dark : theme.light
}

/**
 * The inline properties a mode writes, as `[--theme-<name>, value]` pairs. A name or value
 * outside the grammar is dropped: Rust already validated it, so this only catches a stale or
 * tampered cache and a bug, never a theme author.
 */
export function themeProperties(inputs: ModePayload['inputs']): [string, string][] {
  const properties: [string, string][] = []
  for (const [name, value] of Object.entries(inputs)) {
    if (THEME_INPUT_NAME.test(name) && typeof value === 'string' && CANONICAL_COLOR.test(value)) {
      properties.push([`--theme-${name}`, value])
    }
  }
  return properties
}

/** A canonical color's channels for a native window fill, or `null` for anything else or a see-through one. */
export function opaqueFill(hex: string): [number, number, number, number] | null {
  if (!CANONICAL_COLOR.test(hex)) return null
  const channel = (at: number) => parseInt(hex.slice(at, at + 2), 16)
  if (channel(7) !== 255) return null
  return [channel(1), channel(3), channel(5), 255]
}
