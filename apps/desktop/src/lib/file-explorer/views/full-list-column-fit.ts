/**
 * Which Full-view columns a row draws: the tab's visibility, narrowed to what
 * the rows can fill (`wantedColumns`), then narrowed to what fits the pane
 * (`fitFullListColumns`), Finder-style: as the pane narrows, `FIT_DROP_ORDER`
 * drops one column at a time so Name keeps a readable width. Pure, so `FullList`
 * and its tests share one answer; the rationale and the threshold numbers are in
 * `DETAILS.md` § "Narrow panes drop columns".
 */

import {
  COLUMN_ORDER,
  FIT_DROP_ORDER,
  type ColumnId,
  type OptionalColumn,
  type VisibleColumns,
} from './full-list-column-model'

/**
 * The Name column's floor at 100 % text size: about 18 average characters, room
 * for a name to read before middle-truncation eats it. Scales with text size,
 * like every other track.
 */
export const FULL_NAME_MIN_WIDTH = 120

/**
 * A row's horizontal space outside its grid tracks: `.file-entry`'s
 * `--spacing-sm` padding plus `.listbox-region`'s `--spacing-xs` gutter, both
 * sides. Keep in sync with those rules in `FullList.svelte`.
 */
export const ROW_INLINE_CHROME = 24

/** `.file-entry`'s `gap` (`--spacing-sm`) between grid tracks. */
export const TRACK_GAP = 8

/**
 * The columns this list would draw with room to spare: the tab's toggles, minus a
 * track its rows can't fill. Name is always in. Ext follows the SETTING only (the
 * fit decides a narrow pane's Ext), and Git is automatic.
 */
export function wantedColumns(args: {
  visible: VisibleColumns
  /** `false` when no row carries a date (`ListWords.rowsHaveNoDates`, a share list). */
  hasDates: boolean
  /** `false` when no row carries a size (`ListWords.rowsHaveNoSizes`, a share list). */
  hasSizes: boolean
  /** `listing.showExtensionInName`: the extension rides in Name, so no Ext track. */
  showExtensionInName: boolean
  /** The Git status column is on and the folder is in a worktree. */
  git: boolean
}): ReadonlySet<ColumnId> {
  const { visible, hasDates, hasSizes, showExtensionInName, git } = args
  const has: Record<ColumnId, boolean> = {
    name: true,
    git,
    ext: !showExtensionInName,
    tags: visible.has('tags'),
    size: hasSizes && visible.has('size'),
    date: hasDates && visible.has('date'),
    attributes: visible.has('attributes'),
  }
  return new Set(COLUMN_ORDER.filter((column) => has[column]))
}

/**
 * The `wanted` columns that fit this pane: drops `FIT_DROP_ORDER` one column at a time
 * until Name keeps `FULL_NAME_MIN_WIDTH` × the text scale, or nothing droppable is left.
 */
export function fitFullListColumns(args: {
  /** The scroll surface's `clientWidth` (scrollbar already excluded); 0 while unmeasured. */
  rowAreaWidth: number
  iconWidth: number
  /** What the row would draw with room to spare (`wantedColumns`). */
  wanted: ReadonlySet<ColumnId>
  /**
   * Every optional track's width. Measure them independently of this fit (with the
   * `showExtensionInName` SETTING, not the fitted layout), or dropping Ext measures
   * `ext: 0`, which makes it fit again, and the column flaps.
   */
  widths: Record<OptionalColumn, number>
  /** The effective text-size scale (system × user). */
  scale: number
}): ReadonlySet<ColumnId> {
  const { rowAreaWidth, iconWidth, wanted, widths, scale } = args
  // Unmeasured (first paint, or a layout-less environment): everything wanted.
  if (rowAreaWidth <= 0) return wanted

  const nameMin = FULL_NAME_MIN_WIDTH * scale
  const shown = new Set(wanted)
  // Every non-Name track costs its width plus one gap, the icon included.
  const nameWidth = (): number => {
    let used = iconWidth + TRACK_GAP
    for (const column of shown) if (column !== 'name') used += widths[column] + TRACK_GAP
    return rowAreaWidth - ROW_INLINE_CHROME - used
  }
  for (const column of FIT_DROP_ORDER) {
    if (nameWidth() >= nameMin) break
    shown.delete(column)
  }
  return shown
}
