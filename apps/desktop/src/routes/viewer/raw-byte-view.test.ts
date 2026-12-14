import { describe, expect, it } from 'vitest'
import {
  byteCharacters,
  bytesPerRawRow,
  firstRawRow,
  formatRawRow,
  formatRawRowCells,
  isRawScrollScaled,
  markRawRow,
  rawChunkRows,
  rawKeyTopRow,
  rawMatchOwners,
  rawRowCount,
  revealRawTopRow,
  scrollTopForRawRow,
  wheelRowStep,
} from './raw-byte-view'

describe('raw byte views', () => {
  it('keeps line breaks and invalid UTF-8 in their byte positions', () => {
    expect(byteCharacters([0, 0x41, 0x0a, 0x80, 0xff])).toBe('·A··ÿ')
    expect(formatRawRow([0, 0x41, 0x0a, 0xff], 16, 100, 'hex')).toEqual({
      offset: '00000010',
      hex: '00 41 0A FF'.padEnd(47, ' '),
      characters: '·A·ÿ',
    })
  })

  it('uses fixed byte widths in binary and hex modes', () => {
    expect(bytesPerRawRow('binary')).toBe(64)
    expect(bytesPerRawRow('hex')).toBe(16)
    expect(rawRowCount(65, 'binary')).toBe(2)
    expect(rawRowCount(65, 'hex')).toBe(5)
  })

  it('can reach the end of a very large file with a bounded scrollbar', () => {
    const rows = rawRowCount(50_000_000_000, 'hex')
    const top = scrollTopForRawRow(rows, 600, rows)
    expect(firstRawRow(top, 600, rows)).toBe(rows - 30)
  })

  it('knows when the scrollbar is scaled, so row stepping takes over', () => {
    expect(isRawScrollScaled(rawRowCount(1_000_000, 'hex'))).toBe(false)
    expect(isRawScrollScaled(rawRowCount(50_000_000_000, 'hex'))).toBe(true)
  })

  it('turns wheel deltas into whole rows, carrying the remainder between events', () => {
    // Pixel deltas (trackpads): 20 px is one row, and a 10 px nudge waits for the next one.
    expect(wheelRowStep({ deltaY: 45, deltaMode: 0, viewportRows: 30, carry: 0 })).toEqual({ rows: 2, carry: 5 })
    expect(wheelRowStep({ deltaY: 10, deltaMode: 0, viewportRows: 30, carry: 5 })).toEqual({ rows: 0, carry: 15 })
    expect(wheelRowStep({ deltaY: 5, deltaMode: 0, viewportRows: 30, carry: 15 })).toEqual({ rows: 1, carry: 0 })
    expect(wheelRowStep({ deltaY: -45, deltaMode: 0, viewportRows: 30, carry: 0 })).toEqual({ rows: -2, carry: -5 })
    // Line and page deltas (mouse wheels, some drivers).
    expect(wheelRowStep({ deltaY: 3, deltaMode: 1, viewportRows: 30, carry: 0 })).toEqual({ rows: 3, carry: 0 })
    expect(wheelRowStep({ deltaY: 1, deltaMode: 2, viewportRows: 30, carry: 0 })).toEqual({ rows: 30, carry: 0 })
  })

  it('moves the top row one row or one page per key, clamped to the file', () => {
    const total = 1_000_000_000
    expect(rawKeyTopRow({ key: 'ArrowDown', topRow: 500, viewportRows: 30, totalRows: total })).toBe(501)
    expect(rawKeyTopRow({ key: 'ArrowUp', topRow: 500, viewportRows: 30, totalRows: total })).toBe(499)
    expect(rawKeyTopRow({ key: 'PageDown', topRow: 500, viewportRows: 30, totalRows: total })).toBe(529)
    expect(rawKeyTopRow({ key: 'PageUp', topRow: 500, viewportRows: 30, totalRows: total })).toBe(471)
    expect(rawKeyTopRow({ key: 'Home', topRow: 500, viewportRows: 30, totalRows: total })).toBe(0)
    expect(rawKeyTopRow({ key: 'End', topRow: 500, viewportRows: 30, totalRows: total })).toBe(total - 30)
    expect(rawKeyTopRow({ key: 'ArrowUp', topRow: 0, viewportRows: 30, totalRows: total })).toBe(0)
    expect(rawKeyTopRow({ key: 'a', topRow: 500, viewportRows: 30, totalRows: total })).toBeNull()
  })

  it('formats the rows a fetched chunk covers, at their own byte offsets', () => {
    const bytes = Array.from({ length: 40 }, (_, i) => 0x41 + (i % 26))
    const rows = rawChunkRows({ chunk: { startRow: 10, bytes }, mode: 'hex', totalBytes: 1000 })
    expect(rows.map((row) => row.offset)).toEqual(['000000A0', '000000B0', '000000C0'])
    expect(rows[2].characters).toBe('GHIJKLMN')
  })

  it('flags the cells the differs bitmask marks, counting from the row’s first byte', () => {
    // Bits 9 and 10 of the chunk: the row starts at chunk byte 8, so its 2nd and 3rd bytes.
    expect(formatRawRowCells([0x41, 0x0a, 0xff], [0, 0b110], 8)).toEqual([
      { hex: '41', character: 'A', differs: false },
      { hex: '0A', character: '·', differs: true },
      { hex: 'FF', character: 'ÿ', differs: true },
    ])
    expect(formatRawRowCells([], [1], 0)).toEqual([])
  })

  it('adds cells to chunk rows only when the chunk carries a differs mask', () => {
    const plain = rawChunkRows({ chunk: { startRow: 0, bytes: [1, 2] }, mode: 'hex', totalBytes: 2 })
    expect(plain[0].cells).toBeUndefined()
    const compared = rawChunkRows({
      chunk: { startRow: 0, bytes: [1, 2], differs: [0b10] },
      mode: 'hex',
      totalBytes: 2,
    })
    expect(compared[0].cells?.map((c) => c.differs)).toEqual([false, true])
  })
})

describe('raw view helpers with another row height (the compare window)', () => {
  const rowHeight = 18

  it('keeps the raw row height as the default', () => {
    expect(isRawScrollScaled(400_000)).toBe(isRawScrollScaled(400_000, 20))
    expect(firstRawRow(2000, 600, 10_000)).toBe(firstRawRow(2000, 600, 10_000, 20))
  })

  it('scales the scrollbar by the given height, not the raw one', () => {
    // 8,000,000 px of scroll height holds 444,444 rows of 18 px but only 400,000 of 20 px.
    expect(isRawScrollScaled(420_000, rowHeight)).toBe(false)
    expect(isRawScrollScaled(420_000)).toBe(true)
  })

  it('maps scroll positions and rows both ways at that height', () => {
    expect(firstRawRow(180, 600, 1000, rowHeight)).toBe(10)
    expect(scrollTopForRawRow(10, 600, 1000, rowHeight)).toBe(180)
    const rows = 50_000_000
    const top = scrollTopForRawRow(rows, 600, rows, rowHeight)
    expect(firstRawRow(top, 600, rows, rowHeight)).toBe(rows - Math.ceil(600 / rowHeight))
  })

  it('carries a wheel remainder in that height', () => {
    expect(wheelRowStep({ deltaY: 40, deltaMode: 0, viewportRows: 30, carry: 0, rowHeight })).toEqual({
      rows: 2,
      carry: 4,
    })
  })
})

describe('byte search matches in the raw views', () => {
  const matches = { offsets: [2, 14, 40], length: 4, current: 1 }

  it('names the match covering each byte, and nothing for a row no match touches', () => {
    expect(rawMatchOwners(0, 16, matches)).toEqual([-1, -1, 0, 0, 0, 0, -1, -1, -1, -1, -1, -1, -1, -1, 1, 1])
    // The match at 14 runs into the next row.
    expect(rawMatchOwners(16, 16, matches)?.slice(0, 3)).toEqual([1, 1, -1])
    expect(rawMatchOwners(48, 16, matches)).toBeNull()
    expect(rawMatchOwners(0, 16, null)).toBeNull()
    expect(rawMatchOwners(0, 16, { offsets: [], length: 4, current: -1 })).toBeNull()
  })

  it('finds a row’s matches among 100,000 by binary search', () => {
    const offsets = Array.from({ length: 100_000 }, (_, i) => i * 10)
    const owners = rawMatchOwners(500_000, 16, { offsets, length: 2, current: -1 })
    expect(owners?.indexOf(50_000)).toBe(0)
    expect(owners?.indexOf(50_001)).toBe(10)
  })

  it('cuts both columns at the matches, the current one apart, the hex spaces inside a match only', () => {
    const bytes = [0x00, 0x50, 0x4b, 0x03, 0x04, 0x41]
    const marked = markRawRow(bytes, [-1, 0, 0, -1, 1, 1], 1)
    expect(marked.hex).toEqual([
      { text: '00 ', mark: 'none' },
      { text: '50 4B', mark: 'match' },
      { text: ' 03 ', mark: 'none' },
      { text: '04 41', mark: 'current' },
      { text: ' '.repeat(47 - 17), mark: 'none' },
    ])
    expect(marked.characters).toEqual([
      { text: '·', mark: 'none' },
      { text: 'PK', mark: 'match' },
      { text: '·', mark: 'none' },
      { text: '·A', mark: 'current' },
    ])
  })

  it('keeps two touching matches apart in the hex column', () => {
    const marked = markRawRow([0x00, 0x00], [0, 1], -1)
    expect(marked.hex.slice(0, 3)).toEqual([
      { text: '00', mark: 'match' },
      { text: ' ', mark: 'none' },
      { text: '00', mark: 'match' },
    ])
  })

  it('marks only the rows a match touches when a chunk is cut into rows', () => {
    const chunk = { startRow: 0, bytes: Array.from({ length: 64 }, (_, i) => i) }
    const rows = rawChunkRows({ chunk, mode: 'hex', totalBytes: 64, matches })
    expect(rows.map((row) => row.marked !== undefined)).toEqual([true, true, true, false])
    // The marked runs spell the same text the plain row would.
    expect(rows[0].marked?.hex.map((s) => s.text).join('')).toBe(rows[0].hex)
    expect(rows[0].marked?.characters.map((s) => s.text).join('')).toBe(rows[0].characters)
  })

  it('reveals a match’s row a third of the way down, and leaves one already in view alone', () => {
    expect(revealRawTopRow({ row: 50, topRow: 40, viewportRows: 30, totalRows: 1000 })).toBe(40)
    expect(revealRawTopRow({ row: 500, topRow: 40, viewportRows: 30, totalRows: 1000 })).toBe(490)
    expect(revealRawTopRow({ row: 3, topRow: 40, viewportRows: 30, totalRows: 1000 })).toBe(0)
    expect(revealRawTopRow({ row: 999, topRow: 0, viewportRows: 30, totalRows: 1000 })).toBe(970)
  })
})
