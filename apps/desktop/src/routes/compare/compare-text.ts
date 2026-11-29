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
 * The 1-based line range a change block covers on the LEFT side, or on the right for a block
 * that only adds. Never across both: their numbers drift apart, and left 11 against right 111
 * is one line, not "lines 11–111". `null` when no row in it has a line number (the rows
 * weren't fetched).
 */
export function changeLineSpan(rows: readonly (CompareRow | undefined)[]): { from: number; to: number } | null {
  return sideLineSpan(rows, 'left') ?? sideLineSpan(rows, 'right')
}

function sideLineSpan(
  rows: readonly (CompareRow | undefined)[],
  side: 'left' | 'right',
): { from: number; to: number } | null {
  let from = Infinity
  let to = -Infinity
  for (const row of rows) {
    const lineNumber = row?.[side]?.lineNumber
    if (lineNumber == null) continue
    from = Math.min(from, lineNumber + 1)
    to = Math.max(to, lineNumber + 1)
  }
  return from === Infinity ? null : { from, to }
}

/** Whether a changed pair differs in nothing but its line ending (an equal row never does). */
export function differsOnlyByEol(row: CompareRow): boolean {
  const { left, right } = row
  return row.kind === 'changed' && left !== null && right !== null && left.text === right.text && left.eol !== right.eol
}

/** The cells' tab stop, in columns; the `CompareRow` rule's `tab-size` pairs with it. */
export const COMPARE_TAB_SIZE = 4

/**
 * East Asian Wide and Fullwidth code points (the blocks that matter for text), which a
 * monospace font draws two columns wide. Sorted `[first, last]` pairs.
 */
const WIDE_RANGES: readonly (readonly [number, number])[] = [
  [0x1100, 0x115f],
  [0x2e80, 0x303e],
  [0x3041, 0x33ff],
  [0x3400, 0x4dbf],
  [0x4e00, 0x9fff],
  [0xa000, 0xa4cf],
  [0xa960, 0xa97f],
  [0xac00, 0xd7a3],
  [0xf900, 0xfaff],
  [0xfe10, 0xfe19],
  [0xfe30, 0xfe6f],
  [0xff00, 0xff60],
  [0xffe0, 0xffe6],
  [0x1f300, 0x1f64f],
  [0x1f900, 0x1f9ff],
  [0x20000, 0x2fffd],
  [0x30000, 0x3fffd],
]

function isWide(codePoint: number): boolean {
  for (const [first, last] of WIDE_RANGES) {
    if (codePoint < first) return false
    if (codePoint <= last) return true
  }
  return false
}

/**
 * How many columns `text` takes in a `white-space: pre` cell: a tab runs to the next stop, a
 * wide character takes two, everything else one (a surrogate pair is one character). Cheap
 * on plain text: below U+1100 there is nothing to look up.
 */
export function textColumns(text: string, tabSize: number = COMPARE_TAB_SIZE): number {
  let columns = 0
  for (let i = 0; i < text.length; i++) {
    const unit = text.charCodeAt(i)
    if (unit === 0x09) {
      columns += tabSize - (columns % tabSize)
      continue
    }
    if (unit < 0x1100) {
      columns++
      continue
    }
    const codePoint = text.codePointAt(i) ?? unit
    if (codePoint > 0xffff) i++
    columns += isWide(codePoint) ? 2 : 1
  }
  return columns
}

/** The widest cell text on each side, in columns, for the horizontal scrollbars' extent. */
export function widestLines(rows: readonly (CompareRow | undefined)[]): { left: number; right: number } {
  let left = 0
  let right = 0
  for (const row of rows) {
    if (!row) continue
    if (row.left) left = Math.max(left, textColumns(row.left.text))
    if (row.right) right = Math.max(right, textColumns(row.right.text))
  }
  return { left, right }
}
