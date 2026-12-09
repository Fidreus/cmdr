/**
 * Reads the colors `getComputedStyle` hands back, for the contrast probe. A theme's tokens are
 * `color-mix()` formulas, and the engine serializes a resolved mix in its interpolation space:
 * `color(srgb …)` for `in srgb`, `oklch(…)` for `in oklch`, plain `rgb()` for everything else. So
 * this parses those, and composites a translucent layer over what's under it.
 *
 * Channels stay unrounded (0–255 with fractions), so a ratio near its target isn't nudged by
 * rounding to hex. An out-of-gamut oklch clamps per channel, as the engine does when it paints.
 */

import type { Rgb } from '#lib/utils/srgb-mix.js'

/** A color with straight (not premultiplied) alpha, 0–1. */
export interface Rgba extends Rgb {
  a: number
}

const NUMBER = String.raw`[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?`
const COMPONENT = String.raw`(?:${NUMBER}(?:%|deg)?|none)`
const FUNCTION = new RegExp(String.raw`^(rgba?|color|oklch|oklab)\(\s*(.*?)\s*\)$`, 'i')
const COMPONENT_ONLY = new RegExp(`^${COMPONENT}$`, 'i')

/**
 * One component: a number, a percentage of `percentOf`, or `none` (CSS's "missing", which
 * computes as zero). `null` when it isn't one.
 */
function component(text: string, percentOf: number): number | null {
  if (!COMPONENT_ONLY.test(text)) return null
  if (text.toLowerCase() === 'none') return 0
  if (text.endsWith('%')) return (parseFloat(text) / 100) * percentOf
  return parseFloat(text)
}

/** Splits `a b c / d` or `a, b, c, d` into the three channels and the alpha (default 1). */
function components(body: string): { channels: string[]; alpha: string | null } | null {
  const halves = body.split('/')
  if (halves.length > 2) return null
  const channels = halves[0].split(/[\s,]+/).filter((part) => part !== '')
  if (halves.length === 2) return channels.length === 3 ? { channels, alpha: halves[1].trim() } : null
  if (channels.length === 4) return { channels: channels.slice(0, 3), alpha: channels[3] }
  return channels.length === 3 ? { channels, alpha: null } : null
}

const clamp01 = (value: number): number => Math.min(1, Math.max(0, value))

function encodeSrgb(linear: number): number {
  const v = clamp01(linear)
  return 255 * (v <= 0.0031308 ? 12.92 * v : 1.055 * Math.pow(v, 1 / 2.4) - 0.055)
}

/** Oklab to sRGB 0–255 (Björn Ottosson's reference matrices, as CSS Color 4 specifies). */
function oklabToRgb(lightness: number, a: number, b: number): Rgb {
  const l = (lightness + 0.3963377774 * a + 0.2158037573 * b) ** 3
  const m = (lightness - 0.1055613458 * a - 0.0638541728 * b) ** 3
  const s = (lightness - 0.0894841775 * a - 1.291485548 * b) ** 3
  return {
    r: encodeSrgb(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s),
    g: encodeSrgb(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s),
    b: encodeSrgb(-0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s),
  }
}

function hexColor(text: string): Rgba | null {
  const match = /^#([\da-f]{3,4}|[\da-f]{6}|[\da-f]{8})$/i.exec(text)
  if (!match) return null
  let digits = match[1]
  if (digits.length <= 4) digits = digits.replace(/[\da-f]/gi, (digit) => digit + digit)
  const channel = (index: number) => parseInt(digits.slice(index * 2, index * 2 + 2), 16)
  return { r: channel(0), g: channel(1), b: channel(2), a: digits.length === 8 ? channel(3) / 255 : 1 }
}

/**
 * A computed color as RGBA, or `null` for a syntax this doesn't read (a wide-gamut space like
 * `display-p3`, a system color): the probe then skips that pair rather than guess.
 */
export function parseComputedColor(value: string): Rgba | null {
  const text = value.trim()
  if (text.toLowerCase() === 'transparent') return { r: 0, g: 0, b: 0, a: 0 }
  if (text.startsWith('#')) return hexColor(text)
  const match = FUNCTION.exec(text)
  if (!match) return null
  const kind = match[1].toLowerCase()
  const body = kind === 'color' ? srgbBody(match[2]) : match[2]
  if (body === null) return null
  const parts = components(body)
  if (!parts) return null
  const alpha = parts.alpha === null ? 1 : component(parts.alpha, 1)
  if (alpha === null) return null
  const rgb =
    kind === 'oklch' || kind === 'oklab' ? oklabChannels(kind, parts.channels) : rgbChannels(kind, parts.channels)
  return rgb === null ? null : { ...rgb, a: clamp01(alpha) }
}

/** The channels of a `color(srgb …)` body, or `null` for any other color space. */
function srgbBody(body: string): string | null {
  const space = /^srgb\s+/i.exec(body)
  return space ? body.slice(space[0].length) : null
}

/** `rgb()`/`rgba()` channels (0–255, percent of 255) or `color(srgb …)` ones (0–1, percent of 1), as 0–255. */
function rgbChannels(kind: string, channels: string[]): Rgb | null {
  const scale = kind === 'color' ? 255 : 1
  const percentOf = kind === 'color' ? 1 : 255
  const [r, g, b] = channels.map((part) => component(part, percentOf))
  if (r === null || g === null || b === null) return null
  return { r: r * scale, g: g * scale, b: b * scale }
}

/** `oklab()` or `oklch()` channels, as sRGB. */
function oklabChannels(kind: 'oklab' | 'oklch', channels: string[]): Rgb | null {
  const lightness = component(channels[0], 1)
  // Chroma's and a/b's percentages are of 0.4 (CSS Color 4).
  const second = component(channels[1], 0.4)
  const third = component(channels[2].replace(/deg$/i, ''), kind === 'oklch' ? 360 : 0.4)
  if (lightness === null || second === null || third === null) return null
  if (kind === 'oklab') return oklabToRgb(lightness, second, third)
  const hue = (third * Math.PI) / 180
  return oklabToRgb(lightness, second * Math.cos(hue), second * Math.sin(hue))
}

/** `top` painted over `under` (opaque), as the screen shows it: an opaque result. */
export function over(top: Rgba, under: Rgb): Rgb {
  return {
    r: top.r * top.a + under.r * (1 - top.a),
    g: top.g * top.a + under.g * (1 - top.a),
    b: top.b * top.a + under.b * (1 - top.a),
  }
}
