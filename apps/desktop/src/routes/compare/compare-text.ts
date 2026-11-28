/**
 * Pure helpers for the text diff view: row geometry, the overview ruler's bucket math, and the
 * facts a change announcement needs. No Svelte, no IPC, so each is unit-tested on its own.
 */
import type { FileEncoding } from '#lib/ipc/bindings.js'
import type { CompareRow, CompareRowKind } from '#lib/tauri-commands/index.js'
import { getEffectiveScale } from '#lib/text-size.svelte.js'

/** The text row height at scale 1, in CSS pixels; the `CompareRow` rule's `calc(18px * var(--font-scale))` pairs with it. */
const COMPARE_ROW_HEIGHT_BASE = 18

/** The row height in CSS pixels at the current text scale. Read inside `$derived` to track a scale change. */
export function compareRowHeight(): number {
  return COMPARE_ROW_HEIGHT_BASE * getEffectiveScale()
}

/** Technical names, not prose: the same in every language. */
const ENCODING_LABELS: Record<FileEncoding, string> = {
  utf8: 'UTF-8',
  utf8WithBom: 'UTF-8 with BOM',
  windows1252: 'Windows-1252',
  iso8859_1: 'ISO-8859-1',
  macRoman: 'Mac Roman',
  usAscii: 'US-ASCII',
  utf16Le: 'UTF-16 LE',
  utf16Be: 'UTF-16 BE',
}

export function encodingLabel(encoding: FileEncoding): string {
  return ENCODING_LABELS[encoding]
}

/** The row a click at `fraction` (0 at the top of the ruler, 1 at the bottom) lands on. */
export function rowForFraction(fraction: number, totalRows: number): number {
  if (totalRows <= 0) return 0
  return Math.max(0, Math.min(totalRows - 1, Math.floor(fraction * totalRows)))
}

/** The top fraction of the ruler's `index`th bucket. */
export function bucketFraction(index: number, bucketCount: number): number {
  return bucketCount <= 0 ? 0 : index / bucketCount
}

/** The row range `[first, last]` a ruler bucket stands for, so a click on it can land on its change. */
export function bucketRows(index: number, bucketCount: number, totalRows: number): { first: number; last: number } {
  if (bucketCount <= 0 || totalRows <= 0) return { first: 0, last: 0 }
  const first = Math.floor((index * totalRows) / bucketCount)
  const last = Math.max(first, Math.ceil(((index + 1) * totalRows) / bucketCount) - 1)
  return { first: Math.min(first, totalRows - 1), last: Math.min(last, totalRows - 1) }
}

/**
 * The rows `[first, last]` of the change block that starts at row `start`: it runs while
 * rows are added, removed, or changed. `rowAt` returns `undefined` for a row not fetched yet,
 * which ends the block (the announcement then names what's known).
 */
export function changeBlockEnd(
  start: number,
  totalRows: number,
  rowAt: (row: number) => CompareRow | undefined,
): number {
  let last = start
  while (last + 1 < totalRows && isChangeKind(rowAt(last + 1)?.kind)) last++
  return last
}

export function isChangeKind(kind: CompareRowKind | undefined): boolean {
  return kind === 'added' || kind === 'removed' || kind === 'changed'
}

/**
 * The 1-based line range a change block covers, across both sides. `null` when no row in it
 * has a line number (the rows weren't fetched).
 */
export function changeLineSpan(rows: readonly (CompareRow | undefined)[]): { from: number; to: number } | null {
  let from = Infinity
  let to = -Infinity
  for (const row of rows) {
    if (!row) continue
    for (const cell of [row.left, row.right]) {
      if (cell?.lineNumber == null) continue
      from = Math.min(from, cell.lineNumber + 1)
      to = Math.max(to, cell.lineNumber + 1)
    }
  }
  return from === Infinity ? null : { from, to }
}

/** Whether two cells of one row differ in nothing but their line ending. */
export function differsOnlyByEol(row: CompareRow): boolean {
  const { left, right } = row
  return left !== null && right !== null && left.text === right.text && left.eol !== right.eol
}

/** The widest cell text on each side, in characters, for the horizontal scrollbars' extent. */
export function widestLines(rows: readonly (CompareRow | undefined)[]): { left: number; right: number } {
  let left = 0
  let right = 0
  for (const row of rows) {
    if (!row) continue
    left = Math.max(left, row.left?.text.length ?? 0)
    right = Math.max(right, row.right?.text.length ?? 0)
  }
  return { left, right }
}
