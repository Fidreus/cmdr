import { readFileSync } from 'node:fs'
import path from 'node:path'
import { describe, expect, it } from 'vitest'
import { contrastRatio } from '#lib/utils/srgb-mix.js'
import {
  TAG_BASE_COLORS,
  TAG_DOT_MIN_RATIO,
  TAG_INK,
  TAG_SURFACE,
  TAG_TEXT_MIN_LC,
  TAG_TEXT_MIN_RATIO,
  adjustTagColor,
  adjustedTagColors,
  apcaLc,
  tagColorPasses,
  type TagColorMode,
} from './tag-colors'

const appCss = readFileSync(path.join(import.meta.dirname, '../../../app.css'), 'utf8')
const MODES: TagColorMode[] = ['light', 'dark']
const SUFFIXES = Object.keys(TAG_BASE_COLORS.light)

/** The `--color-tag-<suffix>` declarations in file order: the light block's seven, then the dark block's. */
function pinnedColors(): Record<TagColorMode, Record<string, string>> {
  const found = [...appCss.matchAll(/--color-tag-(grey|green|purple|blue|yellow|red|orange):\s*(#[0-9a-f]{6});/g)]
  expect(found).toHaveLength(14)
  const toRecord = (slice: RegExpMatchArray[]) => Object.fromEntries(slice.map((m) => [m[1], m[2]]))
  return { light: toRecord(found.slice(0, 7)), dark: toRecord(found.slice(7)) }
}

describe('adjustTagColor', () => {
  it('leaves a color that already clears every bar untouched', () => {
    expect(tagColorPasses('#6fc463', 'dark')).toBe(true)
    expect(adjustTagColor('#6fc463', 'dark')).toBe('#6fc463')
  })

  it('moves a failing base color, and the result clears every bar', () => {
    for (const mode of MODES) {
      for (const [suffix, base] of Object.entries(TAG_BASE_COLORS[mode])) {
        const adjusted = adjustTagColor(base, mode)
        expect(tagColorPasses(adjusted, mode), `${mode} ${suffix}`).toBe(true)
        // It only moves what failed: a base that already passed comes back as it was.
        if (tagColorPasses(base, mode)) expect(adjusted).toBe(base)
      }
    }
  })

  it('darkens a pale light-mode yellow until it reads on white, keeping it yellow-ish', () => {
    const adjusted = adjustTagColor('#e6b93f', 'light')
    expect(adjusted).not.toBe('#e6b93f')
    expect(contrastRatio(adjusted, '#ffffff')).toBeGreaterThanOrEqual(TAG_DOT_MIN_RATIO)
  })
})

describe('the pinned --color-tag-* tokens in app.css', () => {
  it('equal the adjusted palette, so a drifted token (or base color) fails here', () => {
    const pinned = pinnedColors()
    for (const mode of MODES) {
      expect(pinned[mode], `paste these into app.css (${mode})`).toEqual(adjustedTagColors(mode))
    }
  })

  it('clear the pill text floor (WCAG 4.5:1 and APCA Lc 45) and the dot floor (3:1 on the pane)', () => {
    const pinned = pinnedColors()
    for (const mode of MODES) {
      for (const suffix of SUFFIXES) {
        const fill = pinned[mode][suffix]
        const where = `${mode} ${suffix} ${fill}`
        expect(contrastRatio(TAG_INK, fill), where).toBeGreaterThanOrEqual(TAG_TEXT_MIN_RATIO)
        expect(Math.abs(apcaLc(TAG_INK, fill)), where).toBeGreaterThanOrEqual(TAG_TEXT_MIN_LC)
        expect(contrastRatio(fill, TAG_SURFACE[mode]), where).toBeGreaterThanOrEqual(TAG_DOT_MIN_RATIO)
      }
    }
  })

  it('pin the ink and the surfaces the rule assumes', () => {
    expect(appCss).toMatch(new RegExp(`--color-tag-ink:\\s*${TAG_INK};`))
    expect(appCss).toContain(`--color-bg-primary: ${TAG_SURFACE.light};`)
    expect(appCss).toContain(`--color-bg-primary: ${TAG_SURFACE.dark};`)
  })
})
