/**
 * The sync grid's paging: a page that lands after the dialog closed ends the pull, so closing
 * mid-page can't spin the webview's JS thread (#1779).
 */
import { describe, it, expect, vi } from 'vitest'
import type { SyncResult, SyncRow, SyncRowsPage } from '#lib/tauri-commands/sync.js'

const { ipc } = vi.hoisted(() => ({ ipc: { syncGetRows: vi.fn() } }))
vi.mock('#lib/tauri-commands/sync.js', () => ipc)

import { createSyncGrid } from './sync-grid.svelte'

function rowsPage(from: number, size: number): SyncResult<SyncRowsPage> {
  const rows = Array.from({ length: size }, (_, i) => ({ itemId: from + i, depth: 0 }) as unknown as SyncRow)
  return { ok: true, value: { generation: 1, rows } } as SyncResult<SyncRowsPage>
}

/** Lets every queued microtask (and the ones they queue, up to `rounds` deep) run. */
async function drainMicrotasks(rounds = 200): Promise<void> {
  for (let i = 0; i < rounds; i++) await Promise.resolve()
}

describe('createSyncGrid paging', () => {
  it('stops pulling when a page lands after dispose, instead of looping on the cleared rows', async () => {
    let answer: ((page: SyncResult<SyncRowsPage>) => void) | undefined
    ipc.syncGetRows.mockImplementation(
      () =>
        new Promise<SyncResult<SyncRowsPage>>((resolve) => {
          answer = resolve
        }),
    )
    // Each pass through the pull loop asks for the session id. A cap turns a spin into a throw,
    // which `pull` catches, so a regression fails here and doesn't hang the worker.
    let asked = 0
    const sessionId = (): string => {
      asked++
      if (asked > 50) throw new Error('the pull loop spun')
      return 'session-1'
    }
    const grid = createSyncGrid({ sessionId })
    grid.reset(1000)
    grid.rows.onRangeChange?.({ start: 0, end: 30 })
    await drainMicrotasks(5)
    expect(ipc.syncGetRows).toHaveBeenCalledTimes(1)
    const askedBeforeClose = asked

    // The dialog closes with the page in flight, then the page lands.
    grid.dispose()
    answer?.(rowsPage(0, 80))
    await drainMicrotasks()

    expect(asked - askedBeforeClose).toBe(0)
    expect(ipc.syncGetRows).toHaveBeenCalledTimes(1)
  })

  it('still moves on to the newer view when a page lands for an older one', async () => {
    const answers: ((page: SyncResult<SyncRowsPage>) => void)[] = []
    ipc.syncGetRows.mockReset()
    ipc.syncGetRows.mockImplementation(
      () =>
        new Promise<SyncResult<SyncRowsPage>>((resolve) => {
          answers.push(resolve)
        }),
    )
    const grid = createSyncGrid({ sessionId: () => 'session-1' })
    grid.reset(1000)
    grid.rows.onRangeChange?.({ start: 0, end: 30 })
    await drainMicrotasks(5)
    expect(answers).toHaveLength(1)

    // A new view while the first page is out: its answer is stale, and the pull asks again.
    grid.reset(500)
    answers[0](rowsPage(0, 80))
    await drainMicrotasks()
    expect(answers).toHaveLength(2)
    answers[1](rowsPage(0, 80))
    await drainMicrotasks()
    expect(grid.rowAt(0)).toBeDefined()
  })
})
