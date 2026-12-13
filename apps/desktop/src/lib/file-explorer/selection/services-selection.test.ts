import { describe, expect, it } from 'vitest'
import { servicesSelectionForPane } from './services-selection'

const listingRows = {
  kind: 'listing',
  listingId: 'listing-1',
  includeHidden: false,
  hasParent: true,
  sequence: 4,
} as const
const SNAPSHOT_PATHS = ['/a/one.txt', '/b/two.txt', '/c/three.txt']
const snapshotRows = { kind: 'snapshot', pathAt: (index: number) => SNAPSHOT_PATHS[index] } as const

describe('servicesSelectionForPane', () => {
  it('sends the selection as backend rows with their revision, never as resolved paths', () => {
    // The whole point of the indices shape: no paths cross IPC, and the backend reads
    // them only when a service asks,
    // refusing them if a watcher insert renumbered the rows since (`sequence`).
    // `..` is pane row 0 here, so pane rows 3 and 7 are backend rows 2 and 6.
    expect(
      servicesSelectionForPane({
        rowsAreOsVisible: true,
        cursorPath: '/dir/cursor.txt',
        selection: { kind: 'rows', indices: [3, 7] },
        rows: listingRows,
      }),
    ).toEqual({
      cursorPath: '/dir/cursor.txt',
      rows: {
        kind: 'listing',
        listingId: 'listing-1',
        selection: { kind: 'rows', indices: [2, 6] },
        includeHidden: false,
        sequence: 4,
      },
    })
  })

  it('sends ⌘A plus one deselection as a range and one exception, never every index (#1969)', () => {
    // 200k files under a `..` row, all selected, then pane row 7 taken out.
    const payload = servicesSelectionForPane({
      rowsAreOsVisible: true,
      cursorPath: '/dir/cursor.txt',
      selection: { kind: 'range', start: 0, end: 200_001, except: [0, 7] },
      rows: listingRows,
    })
    expect(payload).toEqual({
      cursorPath: '/dir/cursor.txt',
      rows: {
        kind: 'listing',
        listingId: 'listing-1',
        selection: { kind: 'range', start: 0, end: 200_000, except: [6] },
        includeHidden: false,
        sequence: 4,
      },
    })
    expect(JSON.stringify(payload).length).toBeLessThan(250)
  })

  it('carries a snapshot range by value, row by row', () => {
    expect(
      servicesSelectionForPane({
        rowsAreOsVisible: true,
        cursorPath: '/a/one.txt',
        selection: { kind: 'range', start: 0, end: 3, except: [1] },
        rows: snapshotRows,
      }),
    ).toEqual({ cursorPath: '/a/one.txt', rows: { kind: 'paths', paths: ['/a/one.txt', '/c/three.txt'] } })
  })

  it('falls back to the cursor row when nothing is selected', () => {
    // Finder's rule, the same one `snapshotContextMenuPaths` follows.
    expect(
      servicesSelectionForPane({
        rowsAreOsVisible: true,
        cursorPath: '/dir/cursor.txt',
        selection: { kind: 'rows', indices: [] },
        rows: listingRows,
      }),
    ).toEqual({ cursorPath: '/dir/cursor.txt', rows: null })
  })

  it('offers nothing at all from a pane whose rows have no file behind them', () => {
    // A phone, an archive's insides, the host list. Handing those to a service
    // would produce file URLs pointing at nothing, so the Services menu has to
    // look exactly as it did before this feature.
    expect(
      servicesSelectionForPane({
        rowsAreOsVisible: false,
        cursorPath: '/mtp/DCIM/photo.jpg',
        selection: { kind: 'rows', indices: [1, 2] },
        rows: listingRows,
      }),
    ).toEqual({ cursorPath: '', rows: null })
  })

  it('carries a snapshot pane by value, since it has no listing to index into', () => {
    expect(
      servicesSelectionForPane({
        rowsAreOsVisible: true,
        cursorPath: '/a/one.txt',
        selection: { kind: 'rows', indices: [0, 2] },
        rows: snapshotRows,
      }),
    ).toEqual({
      cursorPath: '/a/one.txt',
      rows: { kind: 'paths', paths: ['/a/one.txt', '/c/three.txt'] },
    })
  })

  it('drops a snapshot index the rows no longer reach', () => {
    // A selection left over from a longer result set must not smuggle
    // `undefined` into the payload, where it would become the string "undefined".
    expect(
      servicesSelectionForPane({
        rowsAreOsVisible: true,
        cursorPath: '/a/one.txt',
        selection: { kind: 'rows', indices: [1, 99] },
        rows: snapshotRows,
      }),
    ).toEqual({ cursorPath: '/a/one.txt', rows: { kind: 'paths', paths: ['/b/two.txt'] } })
  })

  it('treats a pane with no listing id yet as having no selection', () => {
    // Mid-navigation the pane holds indices but nothing to resolve them against.
    expect(
      servicesSelectionForPane({
        rowsAreOsVisible: true,
        cursorPath: '/dir/cursor.txt',
        selection: { kind: 'rows', indices: [1] },
        rows: { kind: 'listing', listingId: '', includeHidden: false, hasParent: false, sequence: 0 },
      }),
    ).toEqual({ cursorPath: '/dir/cursor.txt', rows: null })
  })

  it('treats a selection of only the `..` row as no selection', () => {
    // `..` names no backend row, so there's nothing to send but the cursor rule.
    expect(
      servicesSelectionForPane({
        rowsAreOsVisible: true,
        cursorPath: '/dir/cursor.txt',
        selection: { kind: 'rows', indices: [0] },
        rows: listingRows,
      }),
    ).toEqual({ cursorPath: '/dir/cursor.txt', rows: null })
  })

  it('reports an empty cursor path when the cursor has no row to offer', () => {
    expect(
      servicesSelectionForPane({
        rowsAreOsVisible: true,
        cursorPath: null,
        selection: { kind: 'rows', indices: [] },
        rows: listingRows,
      }),
    ).toEqual({ cursorPath: '', rows: null })
  })
})
