/**
 * The Finder tag colors, adjusted to our contrast floor, in one place.
 *
 * `TAG_BASE_COLORS` are the on-brand takes on Finder's seven label colors. `adjustTagColor` moves one
 * by the least OKLCH lightness that makes it clear every bar a tag color meets in the file list:
 *
 * - **the pill's text**: `TAG_INK` on the fill, WCAG 4.5:1 AND APCA |Lc| 45 (the app's text floor,
 *   `scripts/check-a11y-contrast/`);
 * - **the dot's non-text contrast**: the fill against the pane's background, WCAG 1.4.11's 3:1.
 *
 * Hue and chroma stay put (chroma only shrinks where a lightness change would leave sRGB), so a tag
 * keeps its identity; a color that already clears the bars isn't touched.
 *
 * The `--color-tag-*` tokens in `app.css` PIN the result (the checker and the browser read CSS, not
 * this file); `tag-colors.test.ts` fails when a token drifts from what this computes. To change a
 * base color, ink, or background: edit it here, run that test, and paste the values it reports.
 */

import { contrastRatio } from '#lib/utils/srgb-mix.js'

export type TagColorMode = 'light' | 'dark'

/** The pill text color, in both modes (`--color-tag-ink`): dark ink over a mid-tone fill. */
export const TAG_INK = '#1a1a1a'

/** The pane background each mode's dots must stand out from (`--color-bg-primary`). */
export const TAG_SURFACE: Record<TagColorMode, string> = { light: '#ffffff', dark: '#1e1e1e' }

/** WCAG 1.4.3 for the pill's text. */
export const TAG_TEXT_MIN_RATIO = 4.5
/** The app's enforced APCA floor for any text (`apcaFloor` in `scripts/check-a11y-contrast/apca.go`). */
export const TAG_TEXT_MIN_LC = 45
/** WCAG 1.4.11 for the dot against the pane. */
export const TAG_DOT_MIN_RATIO = 3

/** Token suffix per Finder color index 1-7 (`--color-tag-<suffix>`). */
export const TAG_COLOR_SUFFIX: Record<number, string> = {
  1: 'grey',
  2: 'green',
  3: 'purple',
  4: 'blue',
  5: 'yellow',
  6: 'red',
  7: 'orange',
}

/** The colors before adjustment: the app's own take on Finder's labels, per mode. */
export const TAG_BASE_COLORS: Record<TagColorMode, Record<string, string>> = {
  light: {
    grey: '#9a9a9e',
    green: '#5aa84f',
    purple: '#a86fd0',
    blue: '#4b8fe0',
    yellow: '#e6b93f',
    red: '#df5b56',
    orange: '#e08a3c',
  },
  dark: {
    grey: '#a8a8ad',
    green: '#6fc463',
    purple: '#bd86e0',
    blue: '#5ea0ee',
    yellow: '#f0c54e',
    red: '#ef6f6a',
    orange: '#f09a4c',
  },
}

// ---- Color math -------------------------------------------------------------------------------

type Triple = [number, number, number]

function hexToChannels(hex: string): Triple {
  const h = hex.replace('#', '')
  return [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16) / 255) as Triple
}

function channelsToHex(c: Triple): string {
  return (
    '#' +
    c
      .map((v) =>
        Math.round(Math.min(1, Math.max(0, v)) * 255)
          .toString(16)
          .padStart(2, '0'),
      )
      .join('')
  )
}

const toLinear = (v: number): number => (v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4))
const toGamma = (v: number): number => (v <= 0.0031308 ? v * 12.92 : 1.055 * Math.pow(v, 1 / 2.4) - 0.055)

/** sRGB hex → OKLCH (`l` 0-1, `c`, `h` in degrees). Björn Ottosson's OKLab. */
function hexToOklch(hex: string): { l: number; c: number; h: number } {
  const [r, g, b] = hexToChannels(hex).map(toLinear) as Triple
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b)
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b)
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b)
  const L = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s
  const A = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s
  const B = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s
  return { l: L, c: Math.hypot(A, B), h: (Math.atan2(B, A) * 180) / Math.PI }
}

/** The linear sRGB triple of an OKLCH color, unclamped (so the caller can tell if it's in gamut). */
function oklchToLinear(l: number, c: number, h: number): Triple {
  const A = c * Math.cos((h * Math.PI) / 180)
  const B = c * Math.sin((h * Math.PI) / 180)
  const lp = (l + 0.3963377774 * A + 0.2158037573 * B) ** 3
  const mp = (l - 0.1055613458 * A - 0.0638541728 * B) ** 3
  const sp = (l - 0.0894841775 * A - 1.291485548 * B) ** 3
  return [
    4.0767416621 * lp - 3.3077115913 * mp + 0.2309699292 * sp,
    -1.2684380046 * lp + 2.6097574011 * mp - 0.3413193965 * sp,
    -0.0041960863 * lp - 0.7034186147 * mp + 1.707614701 * sp,
  ]
}

/** An OKLCH color as hex, shrinking the chroma until it fits sRGB (lightness and hue are kept). */
function oklchToHex(l: number, c: number, h: number): string {
  let chroma = c
  for (let i = 0; i < 80; i++) {
    const lin = oklchToLinear(l, chroma, h)
    if (lin.every((v) => v >= -1e-4 && v <= 1 + 1e-4)) return channelsToHex(lin.map(toGamma) as Triple)
    chroma *= 0.97
  }
  return channelsToHex(oklchToLinear(l, 0, h).map(toGamma) as Triple)
}

// ---- APCA (a port of `APCALc` in scripts/check-a11y-contrast/apca.go; keep the two in step) ----

function apcaY(hex: string): number {
  const [r, g, b] = hexToChannels(hex)
  return 0.2126729 * Math.pow(r, 2.4) + 0.7151522 * Math.pow(g, 2.4) + 0.072175 * Math.pow(b, 2.4)
}

/** Signed APCA Lc for `text` over `bg` (both opaque hex). */
export function apcaLc(text: string, bg: string): number {
  let yTxt = apcaY(text)
  let yBg = apcaY(bg)
  if (yTxt <= 0.022) yTxt += Math.pow(0.022 - yTxt, 1.414)
  if (yBg <= 0.022) yBg += Math.pow(0.022 - yBg, 1.414)
  if (Math.abs(yBg - yTxt) < 0.0005) return 0
  if (yBg > yTxt) {
    const s = (Math.pow(yBg, 0.56) - Math.pow(yTxt, 0.57)) * 1.14
    return s < 0.1 ? 0 : (s - 0.027) * 100
  }
  const s = (Math.pow(yBg, 0.65) - Math.pow(yTxt, 0.62)) * 1.14
  return s > -0.1 ? 0 : (s + 0.027) * 100
}

// ---- The rule ---------------------------------------------------------------------------------

/** What a fill must clear: ink readable on it, and the dot visible on the pane. */
export function tagColorPasses(fill: string, mode: TagColorMode): boolean {
  return (
    contrastRatio(TAG_INK, fill) >= TAG_TEXT_MIN_RATIO &&
    Math.abs(apcaLc(TAG_INK, fill)) >= TAG_TEXT_MIN_LC &&
    contrastRatio(fill, TAG_SURFACE[mode]) >= TAG_DOT_MIN_RATIO
  )
}

/** OKLCH lightness step of the search: 0.001 is finer than one 8-bit channel step anywhere in the range. */
const L_STEP = 0.001

/**
 * `base`, moved by the least OKLCH lightness (either way) that passes `tagColorPasses`. Returns `base`
 * itself when it already does.
 */
export function adjustTagColor(base: string, mode: TagColorMode): string {
  if (tagColorPasses(base, mode)) return base
  const { l, c, h } = hexToOklch(base)
  for (let i = 1; i <= 1000; i++) {
    // At equal distance, prefer the direction that keeps the color closer to the pane's own lightness.
    const towardSurface = mode === 'light' ? -1 : 1
    for (const dir of [towardSurface, -towardSurface]) {
      const candidate = l + dir * i * L_STEP
      if (candidate <= 0 || candidate >= 1) continue
      const hex = oklchToHex(candidate, c, h)
      if (tagColorPasses(hex, mode)) return hex
    }
  }
  throw new Error(`Tag contrast floor unreachable from ${base} (${mode})`)
}

/** The adjusted palette for a mode: token suffix → hex. What `app.css` pins. */
export function adjustedTagColors(mode: TagColorMode): Record<string, string> {
  return Object.fromEntries(
    Object.entries(TAG_BASE_COLORS[mode]).map(([suffix, base]) => [suffix, adjustTagColor(base, mode)]),
  )
}
