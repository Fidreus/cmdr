/**
 * The compare row store: it asks for blocks around the window, once each, walks past a short
 * answer by what the chunk says, drops what a re-layout invalidated, and evicts far blocks.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushSync } from 'svelte'
import type { CompareRow } from '#lib/tauri-commands/index.js'
import { equalRow } from './compare-test-fixtures'

const getRows = vi.hoisted(() => vi.fn())

vi.mock('#lib/tauri-commands/index.js', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  compareGetRows: getRows,
}))

import { createCompareRows, ROW_BLOCK } from './compare-rows.svelte'

/** Answers every request in full, the row at index `i` having text `row-<i>`. */
function answerInFull(): void {
  getRows.mockImplementation(
    (_session: string, from: number, count: number): Promise<{ firstRow: number; rows: CompareRow[] }> =>
      Promise.resolve({
        firstRow: from,
        rows: Array.from({ length: count }, (_, i): CompareRow => equalRow(`row-${String(from + i)}`, from + i)),
      }),
  )
}

function makeStore(window: { from: number; to: number; total: number }) {
  return createCompareRows({
    getSessionId: () => 'session_1',
    getTotalRows: () => window.total,
    getWantedFrom: () => window.from,
    getWantedTo: () => window.to,
  })
}

async function settle(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, 0))
  flushSync()
}

beforeEach(() => {
  getRows.mockReset()
})

describe('createCompareRows', () => {
  it('fetches the block under the window, once, and serves its rows', async () => {
    answerInFull()
    const store = makeStore({ from: 0, to: 30, total: 1000 })

    store.runWindowEffect()
    store.runWindowEffect()
    await settle()

    expect(getRows).toHaveBeenCalledTimes(1)
    expect(getRows).toHaveBeenCalledWith('session_1', 0, ROW_BLOCK)
    expect(store.getRow(0)?.left?.text).toBe('row-0')
    expect(store.getRow(ROW_BLOCK - 1)?.left?.text).toBe(`row-${String(ROW_BLOCK - 1)}`)
    expect(store.getRow(ROW_BLOCK)).toBeUndefined()
  })

  it('walks a window across two blocks and never asks past the last row', async () => {
    answerInFull()
    const store = makeStore({ from: 90, to: 250, total: 230 })

    store.runWindowEffect()
    await settle()

    expect(getRows.mock.calls.map((call: unknown[]) => [call[1], call[2]] as number[])).toEqual([
      [0, 100],
      [100, 100],
      [200, 30],
    ])
    expect(store.getRow(229)).toBeDefined()
    expect(store.getRow(230)).toBeUndefined()
  })

  it('continues from what a short chunk says, not from what was asked', async () => {
    getRows
      .mockResolvedValueOnce({ firstRow: 0, rows: [equalRow('a', 0), equalRow('b', 1)] })
      .mockResolvedValueOnce({ firstRow: 2, rows: [equalRow('c', 2)] })
      .mockResolvedValueOnce({ firstRow: 3, rows: [] })
    const store = makeStore({ from: 0, to: 5, total: 5 })

    store.runWindowEffect()
    await settle()

    expect(getRows.mock.calls.map((call: unknown[]) => call[1] as number)).toEqual([0, 2, 3])
    expect(store.getRow(2)?.left?.text).toBe('c')
    expect(store.getRow(3)).toBeUndefined()
  })

  it('refetches after a reset and ignores an answer from the old layout', async () => {
    let release: (value: unknown) => void = () => undefined
    getRows.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          release = resolve
        }),
    )
    const store = makeStore({ from: 0, to: 10, total: 50 })
    store.runWindowEffect()

    answerInFull()
    store.reset()
    release({ firstRow: 0, rows: [equalRow('stale', 0)] })
    await settle()

    expect(getRows).toHaveBeenCalledTimes(2)
    expect(store.getRow(0)?.left?.text).toBe('row-0')
  })

  it('evicts blocks the window has left far behind', async () => {
    answerInFull()
    const window = { from: 0, to: 10, total: 100_000 }
    const store = makeStore(window)
    store.runWindowEffect()
    await settle()
    expect(store.getRow(0)).toBeDefined()

    window.from = 50_000
    window.to = 50_010
    store.runWindowEffect()
    await settle()

    expect(store.getRow(0)).toBeUndefined()
    expect(store.getRow(50_000)).toBeDefined()
  })

  it('stops after a failure until it is told to retry', async () => {
    getRows.mockRejectedValueOnce(new Error('read_failed'))
    const store = makeStore({ from: 0, to: 10, total: 50 })

    store.runWindowEffect()
    await settle()
    expect(store.failed).toBe(true)

    store.runWindowEffect()
    expect(getRows).toHaveBeenCalledTimes(1)

    answerInFull()
    store.retry()
    await settle()
    expect(store.failed).toBe(false)
    expect(store.getRow(0)).toBeDefined()
  })

  it('ensure() resolves once the asked rows are cached', async () => {
    answerInFull()
    const store = makeStore({ from: 0, to: 10, total: 1000 })

    await store.ensure(450, 20)

    expect(store.getRow(450)?.left?.text).toBe('row-450')
    expect(store.getRow(469)).toBeDefined()
  })

  it('ensure() stops at a re-layout and never leaves a later block wedged as loading', async () => {
    let releaseFirst: (value: unknown) => void = () => undefined
    getRows.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          releaseFirst = resolve
        }),
    )
    const window = { from: 0, to: 10, total: 300 }
    const store = makeStore(window)

    // An announcement asks for blocks 1 and 2; the layout changes while block 1 is in flight.
    const ensured = store.ensure(100, 200)
    answerInFull()
    store.reset()
    releaseFirst({ firstRow: 100, rows: [equalRow('stale', 100)] })
    await ensured
    await settle()

    window.from = 200
    window.to = 210
    store.runWindowEffect()
    await settle()

    expect(store.getRow(200)?.left?.text).toBe('row-200')
    expect(store.getRow(100)).toBeUndefined()
  })
})
