/** The two fixed-width views over the file's original bytes. */
export type RawViewMode = 'binary' | 'hex'

/** A byte range to read: `count` bytes from `offset`. */
export interface ByteRange {
  offset: number
  count: number
}

/** What a `bind:this` on a `RawByteView` can call (a `.ts` type, since the typed lint can't resolve one from a `.svelte` module). */
export interface RawByteViewAPI {
  /** A programmatic jump: puts the row holding `offset` on top, without calling `onOffsetChange`. */
  scrollToOffset: (offset: number) => void
  /** Brings the row holding `offset` into view (a search match), leaving it be when it already shows. */
  revealOffset: (offset: number) => void
  /** Takes keyboard focus back (quietly), so its keys page again after the search bar closes. */
  focus: () => void
}

/** A byte search's matches, as the raw view marks them. */
export interface RawMatches {
  /** Where each match starts, ascending, as the backend found them. */
  offsets: readonly number[]
  /** Every match's length in bytes. */
  length: number
  /** The current match's index in `offsets`, or -1 for none. */
  current: number
}

/** How a run of a row's text is drawn: plain, a match, or the current match. */
export type RawMark = 'none' | 'match' | 'current'

/** A run of a row's text with one mark. */
export interface RawSegment {
  text: string
  mark: RawMark
}

/** A row's two columns cut into runs by mark, when a match touches the row. */
export interface MarkedRawRow {
  hex: RawSegment[]
  characters: RawSegment[]
}

export const RAW_ROW_HEIGHT = 20
export const MAX_RAW_SCROLL_HEIGHT = 8_000_000

export function bytesPerRawRow(mode: RawViewMode): number {
  return mode === 'hex' ? 16 : 64
}

export function rawRowCount(totalBytes: number, mode: RawViewMode): number {
  return Math.ceil(totalBytes / bytesPerRawRow(mode))
}

/** One byte remains one display character, even when it is a newline or invalid UTF-8. */
export function byteCharacters(bytes: readonly number[]): string {
  return bytes
    .map((byte) =>
      (byte >= 0x20 && byte <= 0x7e) || (byte >= 0xa1 && byte !== 0xad) ? String.fromCharCode(byte) : '·',
    )
    .join('')
}

export interface RawRow {
  offset: string
  hex: string
  characters: string
  /** Per-byte cells with the compare's verdict; set only when the chunk carries a `differs` mask. */
  cells?: RawCell[]
  /** The columns cut at search matches; set only when a match touches the row. */
  marked?: MarkedRawRow
}

/** One byte of a row, marked when the other file holds a different byte at the same offset (or none). */
export interface RawCell {
  hex: string
  character: string
  differs: boolean
}

/**
 * The row's bytes as per-byte cells, each flagged from `differs`, the compare's bitmask over the
 * whole chunk (byte `i` is bit `i % 8` of `differs[i >> 3]`, least significant first), read from
 * `first`, the row's index in the chunk. Rust decides what differs (a byte only one file has does).
 */
export function formatRawRowCells(bytes: readonly number[], differs: readonly number[], first: number): RawCell[] {
  return bytes.map((byte, i) => {
    const at = first + i
    return {
      hex: byte.toString(16).toUpperCase().padStart(2, '0'),
      character: byteCharacters([byte]),
      differs: ((differs[at >> 3] ?? 0) >> (at & 7)) % 2 === 1,
    }
  })
}

export function formatRawRow(
  bytes: readonly number[],
  byteOffset: number,
  totalBytes: number,
  mode: RawViewMode,
): RawRow {
  const width = Math.max(8, Math.ceil(Math.log2(Math.max(1, totalBytes)) / 4))
  return {
    offset: byteOffset.toString(16).toUpperCase().padStart(width, '0'),
    hex:
      mode === 'hex'
        ? bytes
            .map((byte) => byte.toString(16).toUpperCase().padStart(2, '0'))
            .join(' ')
            .padEnd(47, ' ')
        : '',
    characters: byteCharacters(bytes),
  }
}

/** One side's bytes from a compare, with the mask of those that differ from the other side's. */
export interface ComparedBytes {
  bytes: number[]
  differs: number[]
}

/** A fetched window of original bytes, starting at a whole row. */
export interface RawChunk {
  startRow: number
  bytes: number[]
  /** When comparing: which of `bytes` differ from the other file's, a bitmask (`formatRawRowCells`). */
  differs?: number[]
}

/** The rows `chunk` covers, each labeled with its own byte offset, and cut at `matches` where one touches it. */
export function rawChunkRows({
  chunk,
  mode,
  totalBytes,
  matches = null,
}: {
  chunk: RawChunk
  mode: RawViewMode
  totalBytes: number
  /** A byte search's matches to mark. */
  matches?: RawMatches | null
}): RawRow[] {
  const perRow = bytesPerRawRow(mode)
  const rows: RawRow[] = []
  for (let start = 0; start < chunk.bytes.length; start += perRow) {
    const offset = (chunk.startRow + start / perRow) * perRow
    const bytes = chunk.bytes.slice(start, start + perRow)
    const row = formatRawRow(bytes, offset, totalBytes, mode)
    if (chunk.differs) row.cells = formatRawRowCells(bytes, chunk.differs, start)
    const owners = rawMatchOwners(offset, bytes.length, matches)
    if (owners && matches) row.marked = markRawRow(bytes, owners, matches.current)
    rows.push(row)
  }
  return rows
}

/**
 * For each of the `count` bytes from `start`, the index of the match covering it (-1 for
 * none), or `null` when no match touches them, the usual case, drawn as plain text. A
 * binary search over the sorted offsets, so a row costs the same with 10 matches or 100,000.
 */
export function rawMatchOwners(start: number, count: number, matches: RawMatches | null): number[] | null {
  if (!matches || matches.length <= 0 || count <= 0) return null
  const { offsets, length } = matches
  let low = 0
  let high = offsets.length
  while (low < high) {
    const mid = (low + high) >>> 1
    if (offsets[mid] + length <= start) low = mid + 1
    else high = mid
  }
  if (low === offsets.length || offsets[low] >= start + count) return null
  const owners = new Array<number>(count).fill(-1)
  for (let i = low; i < offsets.length && offsets[i] < start + count; i++) {
    const from = Math.max(offsets[i], start) - start
    const to = Math.min(offsets[i] + length, start + count) - start
    for (let at = from; at < to; at++) owners[at] = i
  }
  return owners
}

/**
 * Cuts a row's columns into runs by the match each byte belongs to. In the hex column a
 * match takes the spaces between its own bytes, never the space after it, so two matches
 * side by side still read as two.
 */
export function markRawRow(bytes: readonly number[], owners: readonly number[], current: number): MarkedRawRow {
  const markOf = (owner: number): RawMark => (owner < 0 ? 'none' : owner === current ? 'current' : 'match')
  const hex = new SegmentBuilder()
  const characters = new SegmentBuilder()
  bytes.forEach((byte, i) => {
    if (i > 0) hex.add(' ', owners[i] >= 0 && owners[i] === owners[i - 1] ? markOf(owners[i]) : 'none')
    hex.add(byte.toString(16).toUpperCase().padStart(2, '0'), markOf(owners[i]))
    characters.add(byteCharacters([byte]), markOf(owners[i]))
  })
  hex.add(' '.repeat(Math.max(0, 47 - (bytes.length * 3 - 1))), 'none')
  return { hex: hex.segments, characters: characters.segments }
}

/** Appends text to runs, starting a new run only where the mark changes. */
class SegmentBuilder {
  readonly segments: RawSegment[] = []
  add(text: string, mark: RawMark): void {
    if (text === '') return
    const last = this.segments.at(-1)
    if (last && last.mark === mark) last.text += text
    else this.segments.push({ text, mark })
  }
}

/** The top row that shows `row`: unchanged when it already shows, else with `row` a third of the way down. */
export function revealRawTopRow({
  row,
  topRow,
  viewportRows,
  totalRows,
}: {
  row: number
  topRow: number
  viewportRows: number
  totalRows: number
}): number {
  if (row >= topRow && row < topRow + viewportRows) return topRow
  return clampRawTopRow(row - Math.floor(viewportRows / 3), viewportRows, totalRows)
}

/**
 * Past `MAX_RAW_SCROLL_HEIGHT` one scrollbar pixel spans many rows, so the view steps
 * the top row itself for wheel and keys, and the scrollbar only serves big jumps.
 */
export function isRawScrollScaled(totalRows: number, rowHeight: number = RAW_ROW_HEIGHT): boolean {
  return totalRows * rowHeight > MAX_RAW_SCROLL_HEIGHT
}

/** Whole rows a wheel event moves; the sub-row pixel remainder carries to the next event. */
export function wheelRowStep({
  deltaY,
  deltaMode,
  viewportRows,
  carry,
  rowHeight = RAW_ROW_HEIGHT,
}: {
  deltaY: number
  deltaMode: number
  viewportRows: number
  carry: number
  /** The row's pixel height; the raw views' own by default. */
  rowHeight?: number
}): { rows: number; carry: number } {
  if (deltaMode === WheelEvent.DOM_DELTA_LINE) return { rows: Math.trunc(deltaY), carry: 0 }
  if (deltaMode === WheelEvent.DOM_DELTA_PAGE) return { rows: Math.trunc(deltaY * viewportRows), carry: 0 }
  const pixels = carry + deltaY
  const rows = Math.trunc(pixels / rowHeight)
  return { rows, carry: pixels - rows * rowHeight }
}

export function clampRawTopRow(row: number, viewportRows: number, totalRows: number): number {
  return Math.max(0, Math.min(row, totalRows - viewportRows))
}

/** The top row after a navigation key, or `null` when the key doesn't navigate. */
export function rawKeyTopRow({
  key,
  topRow,
  viewportRows,
  totalRows,
}: {
  key: string
  topRow: number
  viewportRows: number
  totalRows: number
}): number | null {
  const page = Math.max(1, viewportRows - 1)
  const next: Record<string, number> = {
    ArrowDown: topRow + 1,
    ArrowUp: topRow - 1,
    PageDown: topRow + page,
    PageUp: topRow - page,
    Home: 0,
    End: totalRows,
  }
  return key in next ? clampRawTopRow(next[key], viewportRows, totalRows) : null
}

/** Maps the bounded DOM scrollbar onto an arbitrarily large row range. */
export function firstRawRow(
  scrollTop: number,
  viewportHeight: number,
  totalRows: number,
  rowHeight: number = RAW_ROW_HEIGHT,
): number {
  if (totalRows === 0) return 0
  const naturalHeight = totalRows * rowHeight
  const scrollHeight = Math.min(naturalHeight, MAX_RAW_SCROLL_HEIGHT)
  const maxScroll = Math.max(0, scrollHeight - viewportHeight)
  const maxFirst = Math.max(0, totalRows - Math.ceil(viewportHeight / rowHeight))
  if (naturalHeight <= MAX_RAW_SCROLL_HEIGHT) return Math.min(maxFirst, Math.floor(scrollTop / rowHeight))
  return maxScroll === 0 ? 0 : Math.min(maxFirst, Math.floor((scrollTop / maxScroll) * maxFirst))
}

export function scrollTopForRawRow(
  row: number,
  viewportHeight: number,
  totalRows: number,
  rowHeight: number = RAW_ROW_HEIGHT,
): number {
  const naturalHeight = totalRows * rowHeight
  const scrollHeight = Math.min(naturalHeight, MAX_RAW_SCROLL_HEIGHT)
  const maxScroll = Math.max(0, scrollHeight - viewportHeight)
  const maxFirst = Math.max(0, totalRows - Math.ceil(viewportHeight / rowHeight))
  if (naturalHeight <= MAX_RAW_SCROLL_HEIGHT) return Math.min(maxScroll, row * rowHeight)
  return maxFirst === 0 ? 0 : (Math.min(row, maxFirst) / maxFirst) * maxScroll
}
