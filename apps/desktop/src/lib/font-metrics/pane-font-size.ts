/**
 * The size file pane rows (Full and Brief) render their text at, at scale 1, in CSS px.
 * Mirrors `--font-size-pane` in `app.css`; every pane width measurer (Brief's font
 * metrics, Full's Ext / Size / date columns) reads this, so change the two together.
 * Its own module so a test that mocks `index.ts` still gets the real number.
 */
export const PANE_FONT_SIZE_PX = 13
