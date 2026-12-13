/**
 * Gradual deselection: each source of the operation this pane started leaves the
 * selection as it finishes (`write-source-items-done`), and only that operation's.
 * The queue runs operations on other lanes at once, and one of them finishing a
 * same-named file must not deselect this pane's row.
 */

import { afterEach, describe, expect, it, vi } from 'vitest'
import { flushSync } from 'svelte'
import { SvelteSet } from 'svelte/reactivity'
import type { WriteSourceItemsDoneEvent } from '#lib/tauri-commands/index.js'
import {
  beginForegroundClaim,
  endForegroundClaim,
  setForegroundOperationId,
} from '#lib/file-operations/foreground-operation.svelte.js'
import { initListingDiffSync, type ListingDiffSyncDeps } from '../pane/listing/listing-diff-sync.svelte'
import { GRADUAL_DESELECT_BATCH_MS, GRADUAL_DESELECT_TRIES } from '../pane/listing/gradual-deselect-batcher'
import { createPaneRowState } from '../pane/listing/pane-row-state'

const ipc = vi.hoisted(() => ({
  sourceDone: null as ((event: WriteSourceItemsDoneEvent) => void) | null,
  findFileIndices: vi.fn((_listingId: string, names: string[]) =>
    Promise.resolve(Object.fromEntries(names.flatMap((name) => (rowOf(name) === null ? [] : [[name, rowOf(name)]])))),
  ),
  getSelectionSnapshot: vi.fn(() => Promise.resolve({ paths: [], fileCount: 0, folderCount: 0 })),
}))
vi.mock('#lib/tauri-commands/index.js', () => ({
  onDirectoryDiff: () => Promise.resolve(() => {}),
  onDirectoryDeleted: () => Promise.resolve(() => {}),
  onListingRespelled: () => Promise.resolve(() => {}),
  onWriteSourceItemsDone: (callback: (event: WriteSourceItemsDoneEvent) => void) => {
    ipc.sourceDone = callback
    return Promise.resolve(() => {})
  },
  findFileIndices: ipc.findFileIndices,
  getSelectionSnapshot: ipc.getSelectionSnapshot,
}))
/** Where the fake listing keeps a name: `a.txt` at row 3, `fN.txt` at row N. */
function rowOf(name: string): number | null {
  if (name === 'a.txt') return 3
  return /^f(\d+)\.txt$/.test(name) ? Number(name.slice(1, -4)) : null
}

vi.mock('#lib/logging/logger.js', () => ({ getAppLogger: () => ({ info: vi.fn() }) }))

let dispose = () => {}
afterEach(() => {
  dispose()
  setForegroundOperationId(null)
  vi.clearAllMocks()
})

/**
 * A pane whose `a.txt` (row 3) is selected for the operation it started. `'all'` is the
 * ⌘A shape: rows 1–4 selected, and the snapshot holds `'all'` in place of a name list.
 */
function pane(snapshot: 'names' | 'all' = 'names') {
  const selected = new SvelteSet(snapshot === 'all' ? [1, 2, 3, 4] : [3])
  const removeIndices = vi.fn((indices: Iterable<number>) => {
    for (const i of indices) selected.delete(i)
  })
  const rows = createPaneRowState({ getListingId: () => 'L', getLoading: () => false, getOperationActive: () => true })
  rows.initialize()
  const names = snapshot === 'all' ? 'all' : ['a.txt']
  const deps = {
    rowState: rows,
    selection: { selectedIndices: selected, getSelectedIndices: () => [...selected], removeIndices },
    rename: { active: false },
    renameFlow: { pendingCursorName: null },
    getListingId: () => 'L',
    getIncludeHidden: () => true,
    getHasParent: () => false,
    getOperationSelectedNames: () => names,
  } as unknown as ListingDiffSyncDeps
  dispose = $effect.root(() => {
    initListingDiffSync(deps)
  })
  flushSync()
  return Object.assign(selected, { removeIndices })
}

function done(operationId: string, sourcePath = '/src/a.txt'): void {
  if (!ipc.sourceDone) throw new Error('the listener never registered')
  ipc.sourceDone({ operationId, items: [{ sourcePath, outcome: 'done', sourceRemoved: false, skipReason: null }] })
}

/** Past the IPC round trips and the batch window (`GRADUAL_DESELECT_BATCH_MS`). */
async function settle(): Promise<void> {
  for (let i = 0; i < 5; i++) await new Promise((resolve) => setTimeout(resolve, 0))
  await new Promise((resolve) => setTimeout(resolve, GRADUAL_DESELECT_BATCH_MS + 5))
  flushSync()
}

describe('gradual deselection', () => {
  it('deselects a source of the operation this pane started as it finishes', async () => {
    setForegroundOperationId('op-mine')
    const selected = pane()
    done('op-mine')
    await settle()
    expect(selected.has(3)).toBe(false)
  })

  it('deselects each finished source of a ⌘A operation and leaves the rest selected', async () => {
    setForegroundOperationId('op-mine')
    const selected = pane('all')
    done('op-mine')
    await settle()
    expect([...selected].sort()).toEqual([1, 2, 4])
  })

  it('a burst of finished sources leaves the selection in one write', async () => {
    setForegroundOperationId('op-mine')
    const selected = pane('all')
    done('op-mine', '/src/f1.txt')
    done('op-mine', '/src/f2.txt')
    done('op-mine', '/src/f4.txt')
    await settle()
    expect([...selected]).toEqual([3])
    expect(selected.removeIndices).toHaveBeenCalledTimes(1)
  })

  it('deselects every source one backend batch carries', async () => {
    setForegroundOperationId('op-mine')
    const selected = pane('all')
    const item = (sourcePath: string) => ({
      sourcePath,
      outcome: 'done' as const,
      sourceRemoved: true,
      skipReason: null,
    })
    ipc.sourceDone?.({ operationId: 'op-mine', items: [item('/src/f1.txt'), item('/src/f4.txt')] })
    await settle()
    expect([...selected].sort()).toEqual([2, 3])
  })

  it('resolves a whole batch with one lookup and one fence, never one round trip per source', async () => {
    setForegroundOperationId('op-mine')
    const selected = pane('all')
    for (const n of [1, 2, 4]) done('op-mine', `/src/f${String(n)}.txt`)
    await settle()
    expect(ipc.findFileIndices).toHaveBeenCalledTimes(1)
    expect(ipc.findFileIndices).toHaveBeenCalledWith('L', ['f1.txt', 'f2.txt', 'f4.txt'], true)
    expect(ipc.getSelectionSnapshot).toHaveBeenCalledTimes(1)
    expect(selected.removeIndices).toHaveBeenCalledTimes(1)
  })

  it('sends a batch round again when the rows moved under its lookup', async () => {
    setForegroundOperationId('op-mine')
    const selected = pane()
    ipc.getSelectionSnapshot.mockRejectedValueOnce(new Error('changed'))
    done('op-mine')
    await settle()
    await settle()
    expect(ipc.findFileIndices).toHaveBeenCalledTimes(2)
    expect(selected.has(3)).toBe(false)
  })

  it('gives up on a row after a bounded number of tries and leaves it selected', async () => {
    setForegroundOperationId('op-mine')
    const selected = pane()
    ipc.getSelectionSnapshot.mockRejectedValue(new Error('changed'))
    done('op-mine')
    for (let i = 0; i <= GRADUAL_DESELECT_TRIES; i++) await settle()
    expect(ipc.findFileIndices).toHaveBeenCalledTimes(GRADUAL_DESELECT_TRIES)
    expect(selected.has(3)).toBe(true)
    ipc.getSelectionSnapshot.mockImplementation(() => Promise.resolve({ paths: [], fileCount: 0, folderCount: 0 }))
  })

  it('leaves a same-named row alone when another operation finishes its own', async () => {
    setForegroundOperationId('op-mine')
    const selected = pane()
    done('op-other-lane')
    await settle()
    expect(selected.has(3)).toBe(true)
    expect(ipc.findFileIndices).not.toHaveBeenCalled()
  })

  it('holds an event that beats the start command’s answer until the operation is named', async () => {
    beginForegroundClaim()
    const selected = pane()
    done('op-other-lane')
    done('op-mine')
    await settle()
    expect(selected.has(3)).toBe(true)

    setForegroundOperationId('op-mine')
    endForegroundClaim()
    await settle()
    expect(selected.has(3)).toBe(false)
    expect(ipc.findFileIndices).toHaveBeenCalledTimes(1)
  })
})
