import { describe, expect, it } from 'vitest'

import type { PaneSelection } from '#lib/ipc/bindings.js'

import { isEmptySelection, selectionIndices, toBackendSelection } from './backend-selection'

describe('toBackendSelection', () => {
  it('shifts a range and its exceptions past the `..` row, dropping `..` itself', () => {
    // ⌘A over 200k files under a `..` row, then one row deselected: still four numbers on the wire.
    const selection = toBackendSelection({ kind: 'range', start: 0, end: 200_001, except: [0, 7] }, true)
    expect(selection).toEqual({ kind: 'range', start: 0, end: 200_000, except: [6] })
  })

  it('shifts rows past the `..` row and drops `..`', () => {
    expect(toBackendSelection({ kind: 'rows', indices: [0, 3, 8] }, true)).toEqual({ kind: 'rows', indices: [2, 7] })
  })

  it('passes a pane without a `..` row through unchanged', () => {
    const selection: PaneSelection = { kind: 'range', start: 0, end: 5, except: [2] }
    expect(toBackendSelection(selection, false)).toBe(selection)
  })
})

describe('isEmptySelection', () => {
  it('reads both shapes', () => {
    expect(isEmptySelection({ kind: 'rows', indices: [] })).toBe(true)
    expect(isEmptySelection({ kind: 'range', start: 0, end: 2, except: [0, 1] })).toBe(true)
    expect(isEmptySelection({ kind: 'range', start: 0, end: 2, except: [1] })).toBe(false)
  })
})

describe('selectionIndices', () => {
  it('expands a range without its exceptions', () => {
    expect(selectionIndices({ kind: 'range', start: 2, end: 6, except: [4] })).toEqual([2, 3, 5])
    expect(selectionIndices({ kind: 'rows', indices: [1, 9] })).toEqual([1, 9])
  })
})
