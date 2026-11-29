import { describe, expect, it } from 'vitest'
import {
  bucketFraction,
  bucketRows,
  changeBlockEnd,
  changeLineSpan,
  differsOnlyByEol,
  encodingLabel,
  rowForFraction,
  textColumns,
  widestLines,
} from './compare-text'
import { cell, equalRow, row } from './compare-test-fixtures'

describe('overview ruler math', () => {
  it('puts a bucket at its share of the strip', () => {
    expect(bucketFraction(0, 4)).toBe(0)
    expect(bucketFraction(1, 4)).toBe(0.25)
    expect(bucketFraction(3, 4)).toBe(0.75)
    expect(bucketFraction(0, 0)).toBe(0)
  })

  it('turns a click fraction into a row, clamped to the file', () => {
    expect(rowForFraction(0, 1000)).toBe(0)
    expect(rowForFraction(0.5, 1000)).toBe(500)
    expect(rowForFraction(1, 1000)).toBe(999)
    expect(rowForFraction(-0.2, 1000)).toBe(0)
    expect(rowForFraction(0.3, 0)).toBe(0)
  })

  it('names the rows a bucket stands for, covering every row exactly once', () => {
    const covered = new Set<number>()
    for (let bucket = 0; bucket < 512; bucket++) {
      const { first, last } = bucketRows(bucket, 512, 1000)
      for (let r = first; r <= last; r++) covered.add(r)
    }
    expect(covered.size).toBe(1000)
    expect(bucketRows(0, 4, 10)).toEqual({ first: 0, last: 2 })
    expect(bucketRows(3, 4, 10)).toEqual({ first: 7, last: 9 })
  })
})

describe('change facts', () => {
  const rows = [
    equalRow('a', 0),
    row('removed', cell('b', 1), null),
    row('changed', cell('c', 2), cell('c2', 1)),
    row('added', null, cell('d', 2)),
    equalRow('e', 3),
  ]

  it('finds where a change block ends at the first row that is not a change', () => {
    expect(changeBlockEnd(1, rows.length, (i) => rows[i])).toBe(3)
    expect(changeBlockEnd(4, rows.length, (i) => rows[i])).toBe(4)
  })

  it('stops a block at a row that has not arrived', () => {
    expect(changeBlockEnd(1, rows.length, (i) => (i < 3 ? rows[i] : undefined))).toBe(2)
  })

  it("spans the left side's 1-based lines", () => {
    expect(changeLineSpan(rows.slice(1, 4))).toEqual({ from: 2, to: 3 })
    expect(changeLineSpan([undefined])).toBeNull()
  })

  it('never merges the two sides into one range', () => {
    // Left line 11 against right line 111 is a one-line change, not "lines 11–111".
    expect(changeLineSpan([row('changed', cell('x', 10), cell('y', 110))])).toEqual({ from: 11, to: 11 })
    expect(
      changeLineSpan([row('removed', cell('x', 10), null), row('changed', cell('y', 11), cell('z', 110))]),
    ).toEqual({ from: 11, to: 12 })
  })

  it("falls back to the right side's lines for a block that only adds", () => {
    expect(changeLineSpan([row('added', null, cell('x', 110)), row('added', null, cell('y', 111))])).toEqual({
      from: 111,
      to: 112,
    })
  })

  it('knows a pair that differs only by its line ending', () => {
    expect(differsOnlyByEol(row('changed', cell('x', 0, { eol: 'crLf' }), cell('x', 0, { eol: 'lf' })))).toBe(true)
    expect(differsOnlyByEol(row('changed', cell('x', 0), cell('y', 0)))).toBe(false)
    expect(differsOnlyByEol(row('removed', cell('x', 0), null))).toBe(false)
  })

  it('never tags an equal row with its line ending', () => {
    // Under "ignore line endings" a CRLF line and an LF line are equal, and the row says so.
    expect(differsOnlyByEol(row('equal', cell('x', 0, { eol: 'crLf' }), cell('x', 0, { eol: 'lf' })))).toBe(false)
  })

  it('counts a tab to the next tab stop and a wide character as two columns', () => {
    expect(textColumns('abc')).toBe(3)
    expect(textColumns('\tx')).toBe(5)
    expect(textColumns('ab\tx')).toBe(5)
    expect(textColumns('abcd\tx')).toBe(9)
    expect(textColumns('漢字')).toBe(4)
    expect(textColumns('ｱＡ')).toBe(3)
    expect(textColumns('한\t!')).toBe(5)
    // A pair outside the BMP is one character: two columns for a wide one, one for the rest.
    expect(textColumns('𠀀')).toBe(2)
    expect(textColumns('𝔸')).toBe(1)
    expect(textColumns('')).toBe(0)
  })

  it('measures the widest line per side in columns', () => {
    expect(widestLines([row('changed', cell('\t\tx', 0), cell('漢字漢', 0))])).toEqual({ left: 9, right: 6 })
  })

  it('measures the widest line per side', () => {
    expect(
      widestLines([row('changed', cell('abc', 0), cell('abcdef', 0)), row('removed', cell('abcd', 1), null)]),
    ).toEqual({
      left: 4,
      right: 6,
    })
  })

  it('labels encodings with their technical names', () => {
    expect(encodingLabel('utf8')).toBe('UTF-8')
    expect(encodingLabel('windows1252')).toBe('Windows-1252')
  })
})
