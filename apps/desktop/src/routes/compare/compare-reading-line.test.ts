/** Keeping the reading position across a re-layout by line number: which line a row shows. */
import { describe, expect, it } from 'vitest'
import type { CompareLine } from '#lib/tauri-commands/index.js'
import { linesOfRow, readingAnchorAt } from './compare-reading-line'
import { line } from './compare-test-fixtures'

const fold = (foldId: number, hiddenLines: number): CompareLine =>
  line('', null, { kind: 'fold', fold: { foldId, hiddenLines }, eol: null })
const continuation = (text: string): CompareLine => line(text, null)

/** Lines 1–10, a fold hiding 11–50 (id 10), 51, a line 52 over three rows, 53–60. */
function rowsOfLayout(): CompareLine[] {
  const rows: CompareLine[] = []
  for (let n = 1; n <= 10; n++) rows.push(line(`l${String(n)}`, n))
  rows.push(fold(10, 40))
  rows.push(line('l51', 51))
  rows.push(line('l52a', 52, { continues: true }), continuation('l52b'), continuation('l52c'))
  for (let n = 53; n <= 60; n++) rows.push(line(`l${String(n)}`, n))
  return rows
}

describe('linesOfRow', () => {
  it('names a line row’s own line, a fold’s hidden lines, and nothing for a continuation', () => {
    expect(linesOfRow(3, line('x', 4))).toEqual({ row: 3, first: 4, last: 4 })
    expect(linesOfRow(10, fold(10, 40))).toEqual({ row: 10, first: 11, last: 50 })
    expect(linesOfRow(13, continuation('y'))).toBeNull()
  })
})

describe('readingAnchorAt', () => {
  const rows = rowsOfLayout()
  const at = (row: number) => rows[row] as CompareLine | undefined

  it('anchors on the line a row shows, walking back from a continuation to its start', () => {
    expect(readingAnchorAt(4, at)).toEqual({ line: 5, row: 4 })
    expect(readingAnchorAt(14, at)).toEqual({ line: 52, row: 12 })
  })

  it('anchors a fold row on its first hidden line', () => {
    expect(readingAnchorAt(10, at)).toEqual({ line: 11, row: 10 })
  })

  it('has no anchor on a row that hasn’t arrived', () => {
    expect(readingAnchorAt(99, at)).toBeNull()
  })
})
