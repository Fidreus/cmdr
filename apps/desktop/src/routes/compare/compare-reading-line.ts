/**
 * Keeping the reading position across a re-layout (an ignore toggle, a fold expansion), by LINE
 * number: a new layout renumbers the rows, so the old top row index would show unrelated text.
 * Before the change, `readingAnchorAt` names the left line at the top (from the cached rows);
 * after it, Rust answers the row showing that line in one call (`compare_row_of_line`). Pure.
 */
import type { CompareLine } from '#lib/tauri-commands/index.js'

/** How far back a continuation row walks to the row that starts its line. */
const CONTINUATION_WALK = 50

/** The 1-based left lines one row shows: one for a line's first row, a fold's hidden run for a fold row. */
export interface RowLines {
  row: number
  first: number
  last: number
}

export function linesOfRow(row: number, line: CompareLine): RowLines | null {
  if (line.fold) return { row, first: line.fold.foldId + 1, last: line.fold.foldId + line.fold.hiddenLines }
  return line.lineNumber === null ? null : { row, first: line.lineNumber, last: line.lineNumber }
}

/**
 * The line at row `row` and the row its display starts on: a continuation walks back to its
 * line's first row, a fold names its first hidden line. `null` when the rows aren't cached.
 */
export function readingAnchorAt(
  row: number,
  rowAt: (row: number) => CompareLine | undefined,
): { line: number; row: number } | null {
  for (let index = row; index >= Math.max(0, row - CONTINUATION_WALK); index--) {
    const at = rowAt(index)
    if (!at) return null
    const lines = linesOfRow(index, at)
    if (lines) return { line: lines.first, row: index }
  }
  return null
}
