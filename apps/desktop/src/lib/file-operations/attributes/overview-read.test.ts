/**
 * The dialog's read for a press: it reads the very rows the opener read, through
 * `getAttributesSummary` with the dialog's request id, and passes the answer through. Only a listing
 * that moved on since sends it back to the pane, where another file never stands in for the pressed one.
 */

import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { AttributesOverview } from '#lib/ipc/bindings.js'
import type {
  PressedPane,
  PressedRead,
  PressedRows,
  PressOptions,
} from '#lib/file-explorer/pane/listing/pressed-rows.js'
import type { AttributesSummaryAnswer } from '#lib/tauri-commands/index.js'

const mocks = vi.hoisted(() => ({
  /** What the pane's read answers without reading, or `null` to read `paneRows`. */
  pressed: null as PressedRead<unknown> | null,
  /** The rows the pane's press is on by now. */
  paneRows: { listingId: 'listing-1', backendRows: [5], expectedSequence: 18 },
  selectionReads: [] as PressOptions[],
  cursorReads: [] as unknown[],
  getAttributesSummary: vi.fn(),
  getDeleteSelection: vi.fn(),
}))

vi.mock('#lib/file-explorer/pane/listing/pressed-rows.js', () => ({
  readPressedRows: async (_pane: unknown, read: (rows: PressedRows) => Promise<unknown>, options: PressOptions) => {
    mocks.selectionReads.push(options)
    return mocks.pressed ?? { kind: 'read', value: await read(mocks.paneRows), onSelection: true }
  },
  readCursorRow: async (_pane: unknown, read: (rows: PressedRows) => Promise<unknown>, options: unknown) => {
    mocks.cursorReads.push(options)
    return mocks.pressed ?? { kind: 'read', value: await read(mocks.paneRows), onSelection: false }
  },
}))
vi.mock('#lib/tauri-commands/index.js', () => ({
  getAttributesSummary: mocks.getAttributesSummary,
  getDeleteSelection: mocks.getDeleteSelection,
  asListingLookupError: (error: unknown) =>
    typeof error === 'object' && error !== null && 'refusal' in error ? error.refusal : null,
}))

import { overviewReadForPress, type OpenedPress } from './overview-read'

const pane = {} as PressedPane
const SELECTION: OpenedPress = {
  rows: { listingId: 'listing-1', backendRows: [4, 9], expectedSequence: 17 },
  onSelection: true,
  paths: ['/d/a.txt', '/d/b.txt'],
}
const CURSOR: OpenedPress = {
  rows: { listingId: 'listing-1', backendRows: [3], expectedSequence: 17 },
  onSelection: false,
  paths: ['/d/a.txt'],
}
const ANSWER: AttributesSummaryAnswer = { kind: 'read', overview: { onlyName: null } as AttributesOverview }
const refusedAs = (type: 'changed' | 'gone') => ({ refusal: { type, listingId: 'listing-1' } })

beforeEach(() => {
  mocks.pressed = null
  mocks.selectionReads = []
  mocks.cursorReads = []
  mocks.getAttributesSummary.mockReset().mockResolvedValue(ANSWER)
  mocks.getDeleteSelection.mockReset()
})

describe('overviewReadForPress', () => {
  it.each([
    { on: 'the selection', opened: SELECTION },
    { on: 'the cursor row', opened: CURSOR },
  ])('describes $on as the opener read it, under the request id, wherever the pane went since', async ({ opened }) => {
    expect(await overviewReadForPress(pane, 'root', false, opened)('req-7')).toBe(ANSWER)

    const { backendRows } = opened.rows
    expect(mocks.getAttributesSummary).toHaveBeenCalledExactlyOnceWith(
      'listing-1',
      false,
      backendRows,
      17,
      'root',
      'req-7',
    )
    expect([...mocks.selectionReads, ...mocks.cursorReads]).toEqual([])
  })

  it.each([{ type: 'timedOut' as const }, { type: 'cancelled' as const }, { type: 'volumeGone' as const }])(
    'passes a $type read through for the dialog to word',
    async (failure) => {
      mocks.getAttributesSummary.mockResolvedValue({ kind: 'failed', failure })
      expect(await overviewReadForPress(pane, 'root', true, SELECTION)('req-1')).toEqual({ kind: 'failed', failure })
    },
  )

  it('answers unsettled, and asks no pane, once the listing is gone', async () => {
    mocks.getAttributesSummary.mockRejectedValue(refusedAs('gone'))
    expect(await overviewReadForPress(pane, 'root', true, CURSOR)('req-1')).toEqual({ kind: 'unsettled' })
    expect(mocks.cursorReads).toEqual([])
  })

  it('passes an unexpected throw on', async () => {
    const thrown = new Error('test')
    mocks.getAttributesSummary.mockRejectedValue(thrown)
    await expect(overviewReadForPress(pane, 'root', true, CURSOR)('req-1')).rejects.toBe(thrown)
  })

  describe('in a listing that changed since', () => {
    beforeEach(() => {
      mocks.getAttributesSummary.mockRejectedValueOnce(refusedAs('changed'))
    })

    it('reads the selection where it is now, never the cursor row in its place', async () => {
      expect(await overviewReadForPress(pane, 'root', true, SELECTION)('req-1')).toBe(ANSWER)
      expect(mocks.getAttributesSummary).toHaveBeenLastCalledWith('listing-1', true, [5], 18, 'root', 'req-1')
      expect(mocks.selectionReads).toEqual([{ cursorFallback: false, announce: false }])
    })

    it('answers nothing for a selection cleared since', async () => {
      mocks.pressed = { kind: 'none' }
      expect(await overviewReadForPress(pane, 'root', true, SELECTION)('req-1')).toEqual({ kind: 'nothing' })
    })

    it('answers unsettled when the rows never settled', async () => {
      mocks.pressed = { kind: 'refused' }
      expect(await overviewReadForPress(pane, 'root', true, SELECTION)('req-1')).toEqual({ kind: 'unsettled' })
    })

    it('follows the cursor row to where its file is now', async () => {
      mocks.getDeleteSelection.mockResolvedValue({ paths: ['/d/a.txt'] })
      expect(await overviewReadForPress(pane, 'root', true, CURSOR)('req-1')).toBe(ANSWER)
      expect(mocks.getDeleteSelection).toHaveBeenCalledExactlyOnceWith('listing-1', true, [5], 18, 0)
      expect(mocks.getAttributesSummary).toHaveBeenLastCalledWith('listing-1', true, [5], 18, 'root', 'req-1')
      expect(mocks.cursorReads).toEqual([{ announce: false }])
    })

    it('never describes another file the cursor went to', async () => {
      mocks.getDeleteSelection.mockResolvedValue({ paths: ['/d/other.txt'] })
      expect(await overviewReadForPress(pane, 'root', true, CURSOR)('req-1')).toEqual({ kind: 'nothing' })
      expect(mocks.getAttributesSummary).toHaveBeenCalledTimes(1)
    })
  })
})
