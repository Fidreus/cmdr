/**
 * The pure half of the theme module: which mode of a payload paints, and the narrow grammar a
 * value must pass before it touches CSS. The ES5 preboot in `src/app.html` mirrors both (it can't
 * import), and `scripts/app-theme-preboot.test.ts` holds the two together.
 */

import type { Appearance, ModePayload } from '#lib/ipc/bindings.js'

/** An input's name as the payload spells it (`text-muted`, `house-bg-tertiary`): lowercase kebab, nothing else. */
export const THEME_INPUT_NAME = /^[a-z0-9]+(-[a-z0-9]+)*$/

/** A value as Rust emits it: canonical `#rrggbbaa`. No `url(`, `;`, braces, or anything else gets past this. */
export const CANONICAL_COLOR = /^#[0-9a-f]{8}$/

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
