/**
 * The font file pane rows (Full and Brief) render their text in, read from the pane tokens
 * themselves (`--font-pane`, `--font-size-pane`, `--font-weight-pane`), so every width measurer
 * (Brief's font ID, Full's Ext / Size / date columns) follows whatever the active look and theme
 * set: 13px in the house look (`app.css`), 12px under the Windows look
 * (`app-type-motion-windows.css`), and a theme's own family, size, and weight. Its own module so a
 * test that mocks `index.ts` still gets it.
 */

/**
 * The house look's pane size at scale 1, in CSS px: the answer when no stylesheet resolves the
 * token (unit tests, a page without `app.css`). `pane-font-size.test.ts` pins it to `app.css`.
 */
export const HOUSE_PANE_FONT_SIZE_PX = 13

/**
 * The house look's `--font-system` stack: the family when no stylesheet resolves the token.
 * `pane-font-size.test.ts` pins it to `app.css`.
 */
export const HOUSE_FONT_SYSTEM = '-apple-system, BlinkMacSystemFont, system-ui, sans-serif'

/** The Windows look's `--font-system` stack. `pane-font-size.test.ts` pins it to `app-type-motion-windows.css`. */
export const WINDOWS_FONT_SYSTEM = "'Segoe UI Variable Text', 'Segoe UI', system-ui, sans-serif"

/** The house pane weight (`--font-weight-regular`). */
const HOUSE_PANE_FONT_WEIGHT = 400

function rootStyle(root?: Element): CSSStyleDeclaration | null {
  if (typeof document === 'undefined') return null
  return getComputedStyle(root ?? document.documentElement)
}

/**
 * The `--font-system` stack of the look `root` wears (`data-look`), with no theme on top: the
 * stack a pane in the house look renders in. A theme's `font` or `pane-font` that resolves to
 * anything else is a different pane font.
 */
export function houseFontSystem(root?: Element): string {
  if (typeof document === 'undefined') return HOUSE_FONT_SYSTEM
  const look = (root ?? document.documentElement).getAttribute('data-look')
  return look === 'windows' ? WINDOWS_FONT_SYSTEM : HOUSE_FONT_SYSTEM
}

/**
 * The family the pane rows render in: the `--font-pane` stack `root` resolves (the look's
 * `--font-system` unless a theme sets `font` or `pane-font`), so the measurers measure Segoe UI
 * under the Windows look, a theme's monospace face under that theme, and the Apple system font
 * elsewhere, as the rows draw.
 */
export function paneFontFamily(root?: Element): string {
  const style = rootStyle(root)
  if (!style) return HOUSE_FONT_SYSTEM
  const pane = style.getPropertyValue('--font-pane').trim()
  if (pane !== '') return pane
  const system = style.getPropertyValue('--font-system').trim()
  return system === '' ? HOUSE_FONT_SYSTEM : system
}

/** The weight the pane rows render in (`--font-weight-pane`), 400 when nothing resolves it. */
export function paneFontWeight(root?: Element): number {
  const raw = rootStyle(root)?.getPropertyValue('--font-weight-pane').trim() ?? ''
  const weight = /^\d{3}$/.test(raw) ? Number(raw) : NaN
  return weight >= 100 && weight <= 900 ? weight : HOUSE_PANE_FONT_WEIGHT
}

/** `1rem` at scale 1: the tokens are rem so they follow `--font-scale`, which the measurers apply. */
const REM_PX = 16

/** A `--font-size-pane` value in CSS px at scale 1, or `undefined` for a shape it doesn't know. */
export function parsePaneFontSize(value: string): number | undefined {
  const match = /^(\d+(?:\.\d+)?|\.\d+)(rem|px)$/.exec(value.trim())
  if (!match) return undefined
  const amount = Number(match[1])
  return match[2] === 'rem' ? amount * REM_PX : amount
}

/** The pane size at scale 1 that `root` resolves (the active look's or theme's token), in CSS px. */
export function paneBaseFontPx(root?: Element): number {
  const style = rootStyle(root)
  if (!style) return HOUSE_PANE_FONT_SIZE_PX
  return parsePaneFontSize(style.getPropertyValue('--font-size-pane')) ?? HOUSE_PANE_FONT_SIZE_PX
}

/**
 * The pane's rendered text size at `scale`, in CSS px, the size every measurer must measure at.
 * ❗ It keeps its fraction (to 0.01 px): the rows render at exactly `token × scale` (15.6 px at
 * 120% in the house look), and a whole-pixel measurement drifts with the scale, under-measuring
 * by up to ~3% (14.3 → 14 at 110%), which clipped Brief names and can ellipsize a Size or Ext cell
 * past the measurers' 2 px safety pad.
 */
export function paneFontPx(scale: number, root?: Element): number {
  return Math.max(1, Math.round(paneBaseFontPx(root) * scale * 100) / 100)
}

/** The Canvas `font` shorthand the pane rows render in at `scale`: weight, size, and family, as the rows draw. */
export function paneCanvasFont(scale: number, root?: Element): string {
  return `${String(paneFontWeight(root))} ${String(paneFontPx(scale, root))}px ${paneFontFamily(root)}`
}
