/**
 * The size file pane rows (Full and Brief) render their text at, read from the `--font-size-pane`
 * token itself, so every width measurer (Brief's font ID, Full's Ext / Size / date columns) follows
 * whatever the active look sets: 13px in the house look (`app.css`), 12px under the Windows look
 * (`app-type-motion-windows.css`). Its own module so a test that mocks `index.ts` still gets it.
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

/**
 * The family the pane rows render in: the `--font-system` stack `root` resolves, so the measurers
 * measure Segoe UI under the Windows look and the Apple system font elsewhere, as the rows draw.
 */
export function paneFontFamily(root?: Element): string {
  if (typeof document === 'undefined') return HOUSE_FONT_SYSTEM
  const value = getComputedStyle(root ?? document.documentElement)
    .getPropertyValue('--font-system')
    .trim()
  return value === '' ? HOUSE_FONT_SYSTEM : value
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

/** The pane size at scale 1 that `root` resolves (the active look's token), in CSS px. */
export function paneBaseFontPx(root?: Element): number {
  if (typeof document === 'undefined') return HOUSE_PANE_FONT_SIZE_PX
  const value = getComputedStyle(root ?? document.documentElement).getPropertyValue('--font-size-pane')
  return parsePaneFontSize(value) ?? HOUSE_PANE_FONT_SIZE_PX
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
