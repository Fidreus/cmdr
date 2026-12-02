/**
 * The size file pane rows (Full and Brief) render their text at, at scale 1, in CSS px.
 * Mirrors `--font-size-pane` in `app.css`; every pane width measurer (Brief's font
 * metrics, Full's Ext / Size / date columns) reads it through `paneFontPx`, so change
 * the two together. Its own module so a test that mocks `index.ts` still gets the real number.
 */
export const PANE_FONT_SIZE_PX = 13

/**
 * The pane's rendered text size at `scale`, in CSS px, the size every measurer must
 * measure at. ❗ It keeps its fraction (to 0.01 px): the rows render at exactly
 * `13 px × scale` (15.6 px at 120%), and a whole-pixel measurement drifts with the
 * scale, under-measuring by up to ~3% (14.3 → 14 at 110%), which clipped Brief names
 * and can ellipsize a Size or Ext cell past the measurers' 2 px safety pad.
 */
export function paneFontPx(scale: number): number {
  return Math.max(1, Math.round(PANE_FONT_SIZE_PX * scale * 100) / 100)
}
