/**
 * Pins Windows 11's Mica tokens (`app-window-material.css`): the text the glass child windows draw
 * clears WCAG AA over Mica's real recipe, whatever wallpaper bleeds through, in light and dark,
 * with and without Increase contrast; and the tokens step aside for the opaque fallback. Why the
 * model looks like this: `src/DETAILS.md` § Glass material.
 */
import { describe, expect, it } from 'vitest'
import { contrastRatio, parseHex, toHex } from '#lib/utils/srgb-mix.js'
import { findCssBeyondSafari15 } from '../scripts/vite-webkit-css-floor.ts'
import { findBlock, parseBlocks, readTokenCss } from './css-token-blocks.ts'

const materialCss = readTokenCss('app-window-material.css')
const material = parseBlocks(materialCss)
// `@import` lines carry no block, so drop them before walking.
const app = parseBlocks(readTokenCss('app.css').replace(/@import[^;]*;/g, ''))

const MICA = ":root[data-window-material='mica']:not(.reduce-transparency)"
const DARK = '@media (prefers-color-scheme: dark)'

type Rgb = [number, number, number]

/** Lum() of the W3C compositing spec's non-separable blend modes, on 0..1 sRGB-encoded channels. */
function lum([r, g, b]: Rgb): number {
  return 0.3 * r + 0.59 * g + 0.11 * b
}

/** ClipColor() then SetLum(): `c` moved to luminosity `l`, kept in gamut. */
function setLum(c: Rgb, l: number): Rgb {
  const d = l - lum(c)
  let out: Rgb = [c[0] + d, c[1] + d, c[2] + d]
  const L = lum(out)
  const n = Math.min(...out)
  const x = Math.max(...out)
  if (n < 0) out = out.map((v) => L + ((v - L) * L) / (L - n)) as Rgb
  if (x > 1) out = out.map((v) => L + ((v - L) * (1 - L)) / (x - L)) as Rgb
  return out
}

function mix(front: Rgb, back: Rgb, alpha: number): Rgb {
  return front.map((v, i) => v * alpha + back[i] * (1 - alpha)) as Rgb
}

function rgb(hex: string): Rgb {
  const { r, g, b } = parseHex(hex)
  return [r / 255, g / 255, b / 255]
}

function hex([r, g, b]: Rgb): string {
  return toHex(r * 255, g * 255, b * 255)
}

/**
 * Mica over one (already blurred) wallpaper color, as WinUI builds it
 * (`SystemBackdropBrushFactory.cpp`'s `BuildMicaEffectBrush`, `MicaController.h`'s theme
 * constants): a luminosity blend of the tint at LuminosityOpacity 1 over the wallpaper, then a
 * color blend of the tint at TintOpacity. The effect names are swapped in that file (its own NOTE),
 * so its `Color` mode is the luminosity step.
 */
function mica(wallpaper: Rgb, tint: Rgb, tintOpacity: number): Rgb {
  const luminosityOpacity = 1
  const lit = mix(setLum(wallpaper, lum(tint)), wallpaper, luminosityOpacity)
  return mix(setLum(tint, lum(lit)), lit, tintOpacity)
}

/** Every wallpaper color on a 17-step-per-channel grid (4,913 colors), through Mica. */
function micaSurfaces(tint: string, tintOpacity: number): string[] {
  const steps = 16
  const out: string[] = []
  for (let r = 0; r <= steps; r++)
    for (let g = 0; g <= steps; g++)
      for (let b = 0; b <= steps; b++) out.push(hex(mica([r / steps, g / steps, b / steps], rgb(tint), tintOpacity)))
  return out
}

function over(top: string, bottom: string): string {
  const t = parseHex(top)
  return hex(mix(rgb(top), rgb(bottom), t.a))
}

/** A text token's value in `app.css`, the theme's block first, then the light `:root`. */
function textToken(name: string, chain: Map<string, string>[]): string {
  for (const decls of chain) {
    const value = decls.get(name)
    if (value !== undefined) return value
  }
  throw new Error(`No ${name}`)
}

const TEXT = ['--color-text-primary', '--color-text-secondary', '--color-text-tertiary', '--color-text-quiet']

describe('Mica tokens', () => {
  it('step aside under reduced transparency and contrast themes, so app.css paints the opaque fallback', () => {
    for (const block of material) {
      if (block.selector === ':root') continue
      expect(block.selector).toBe(MICA)
    }
  })

  it('leave the frame to Mica, as Fluent asks', () => {
    const light = findBlock(material, MICA)
    expect(light.get('--color-bg-settings-primary')).toBe('transparent')
    expect(light.get('--color-bg-queue-window')).toBe('transparent')
  })

  it('use only CSS that Safari 15.4 reads (the build fails otherwise)', () => {
    expect(findCssBeyondSafari15(materialCss)).toEqual([])
  })
})

describe('text contrast over Mica', () => {
  const houseLight = findBlock(app, ':root')
  const houseDark = findBlock(app, ':root', [DARK])
  const themes = [
    {
      name: 'light',
      // MicaController.h: sc_lightThemeColor #F3F3F3, sc_lightThemeTintOpacity 0.5. Inactive and
      // fallback: SolidBackgroundFillColorBase #F3F3F3.
      tint: '#f3f3f3',
      tintOpacity: 0.5,
      card: findBlock(material, MICA).get('--color-bg-sidebar-from') ?? '',
      text: [[houseLight], [findBlock(app, 'html.increase-contrast'), houseLight]],
    },
    {
      name: 'dark',
      // sc_darkThemeColor #202020, sc_darkThemeTintOpacity 0.8; SolidBackgroundFillColorBase #202020.
      tint: '#202020',
      tintOpacity: 0.8,
      card: findBlock(material, MICA, [DARK]).get('--color-bg-sidebar-from') ?? '',
      text: [
        [houseDark, houseLight],
        [findBlock(app, 'html.increase-contrast', [DARK]), houseDark, houseLight],
      ],
    },
  ]

  for (const theme of themes) {
    const frame = [theme.tint, ...new Set(micaSurfaces(theme.tint, theme.tintOpacity))]
    const surfaces = [
      { where: 'the frame (Mica itself)', fills: frame },
      { where: 'the sidebar card', fills: frame.map((bg) => over(theme.card, bg)) },
    ]
    for (const [variant, chain] of theme.text.entries()) {
      for (const name of TEXT) {
        const fg = textToken(name, chain)
        for (const { where, fills } of surfaces) {
          const contrast = variant ? 'increased contrast' : 'standard contrast'
          it([theme.name, contrast, name, where, 'at least 4.5:1'].join(' · '), () => {
            const worst = Math.min(...fills.map((bg) => contrastRatio(fg, bg)))
            expect(worst).toBeGreaterThanOrEqual(4.5)
          })
        }
      }
    }
  }
})
