/**
 * Full view's column registry: the ONE place that knows which columns exist, their
 * order, which the user can toggle, which a narrow pane drops first, and what each
 * sorts by. Order, visibility, fit, and widths all iterate these constants, so a new
 * column (or #2132's reordering) is an entry here plus a cell in `FullList.svelte`.
 * ❌ No `if (column === 'tags')` ladders elsewhere. `DETAILS.md` § "Column model".
 *
 * Pure, so the tab state, the view, the menus, and the tests share one answer.
 */

import { dateHeaderSortColumn } from '../displayed-date'
import type { SortColumn } from '../types'
import type { FullColumn } from '#lib/ipc/bindings.js'

/** Every Full-view track after the icon. */
export type ColumnId = 'name' | 'git' | 'ext' | 'tags' | 'size' | 'date' | 'attributes'

/** Every track but Name, which is always there. */
export type OptionalColumn = Exclude<ColumnId, 'name'>

/** The tracks left to right, after the icon. Tags sits right after Ext, where its dots used to ride. */
export const COLUMN_ORDER: readonly ColumnId[] = ['name', 'git', 'ext', 'tags', 'size', 'date', 'attributes']

/**
 * The columns the user shows or hides (View > Columns, the header's right-click menu,
 * the palette). Ext follows `listing.showExtensionInName` and Git is automatic, so
 * neither is here. Generated from Rust's `cmdr_menu::columns::FullColumn`, so the menus
 * and this registry can't drift apart.
 */
export type ToggleableColumn = FullColumn

/** The toggleable columns in menu order (also the persisted array's order, so the JSON stays stable). */
export const TOGGLEABLE_COLUMNS: readonly ToggleableColumn[] = ['tags', 'size', 'date', 'attributes']

/** Which toggleable columns a tab shows. Persisted with the tab (`tab-types.ts`). */
export type VisibleColumns = ReadonlySet<ToggleableColumn>

/** Size and Date, so tabs saved before columns were toggleable look the same. */
export const DEFAULT_VISIBLE: VisibleColumns = new Set<ToggleableColumn>(['size', 'date'])

/** What a too-narrow pane drops first (auto widths only); Name, Git, and Size never drop. */
export const FIT_DROP_ORDER: readonly OptionalColumn[] = ['attributes', 'tags', 'date', 'ext']

export function isToggleableColumn(value: unknown): value is ToggleableColumn {
  return typeof value === 'string' && (TOGGLEABLE_COLUMNS as readonly string[]).includes(value)
}

/**
 * The sort a column's header clicks to, or `null` for one that doesn't sort. The date
 * header sorts by the REQUESTED date (`dateHeaderSortColumn`), so it needs the live sort.
 */
export function sortColumnOf(column: ColumnId, requested: SortColumn | null): SortColumn | null {
  if (column === 'date') return dateHeaderSortColumn(requested)
  return COLUMN_SORTS[column]
}

/** The fixed sorts. Tags and Attributes gain theirs with `SortColumn::Tags` / `::Attributes`. */
const COLUMN_SORTS: Record<Exclude<ColumnId, 'date'>, SortColumn | null> = {
  name: 'name',
  git: null,
  ext: 'extension',
  tags: null,
  size: 'size',
  attributes: null,
}

/**
 * A persisted value read back as a visibility set. Absent or malformed (a tab saved
 * before this feature, a hand-edited file) is `DEFAULT_VISIBLE`, unknown ids drop (a
 * file from a newer build), and an empty array is a valid "all off".
 */
export function parseVisibleColumns(raw: unknown): VisibleColumns {
  if (!Array.isArray(raw)) return new Set(DEFAULT_VISIBLE)
  return new Set(raw.filter(isToggleableColumn))
}

/** The set as a stable array, in `TOGGLEABLE_COLUMNS` order. */
export function serializeVisibleColumns(visible: VisibleColumns): ToggleableColumn[] {
  return TOGGLEABLE_COLUMNS.filter((column) => visible.has(column))
}

/** A copy: a new tab inherits its parent's columns without sharing the set. */
export function copyVisibleColumns(visible: VisibleColumns): VisibleColumns {
  return new Set(visible)
}

/** `visible` with `column` turned on or off: a new set, so two tabs never share one. */
export function withColumnVisible(visible: VisibleColumns, column: ToggleableColumn, on: boolean): VisibleColumns {
  const next = new Set(visible)
  if (on) next.add(column)
  else next.delete(column)
  return next
}
