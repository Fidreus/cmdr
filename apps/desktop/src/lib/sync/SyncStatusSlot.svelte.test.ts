/**
 * The Show row's status slot over a real session whose IPC is mocked: the walk's per-side
 * totals, the content pass's progress, the "Compare N files by content" link starting the pass,
 * "Both folders match", and a lasting notice winning over everything else.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { mount, tick, unmount } from 'svelte'
import type { SyncContentProgress, SyncCounts, SyncReady, SyncWalkProgress } from '#lib/tauri-commands/sync.js'
import SyncStatusSlot from './SyncStatusSlot.svelte'
import { createSyncState, type SyncState } from './sync-state.svelte'
import { REQUEST, REVIEW, primeIpc } from './sync-a11y-fixtures'

const { ipc } = vi.hoisted(() => ({
  ipc: Object.fromEntries(
    [
      'syncOpen',
      'syncWaitReady',
      'syncCancel',
      'syncClose',
      'syncGetRows',
      'syncSetExpanded',
      'syncSetFilters',
      'syncSetAction',
      'syncResetAction',
      'syncSetOptions',
      'syncCompareContents',
      'syncSummary',
      'syncStart',
      'onSyncWalkProgress',
      'onSyncContentProgress',
      'getSyncPresets',
      'saveSyncPreset',
      'deleteSyncPreset',
      'renameSyncPreset',
      'moveSyncPreset',
      'getSyncLastSettings',
      'saveSyncLastSettings',
    ].map((name) => [name, vi.fn()]),
  ),
}))
vi.mock('#lib/tauri-commands/sync.js', () => ipc)

async function settle(): Promise<void> {
  for (let i = 0; i < 4; i++) {
    await tick()
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
}

const COUNTS: SyncCounts = {
  leftToRight: 0,
  equal: 3,
  differs: 0,
  rightToLeft: 0,
  duplicates: 3,
  singles: 0,
  contentPending: 0,
}

function ready(patch: Partial<SyncCounts> = {}, totalRows = 3): { ok: true; value: SyncReady } {
  return { ok: true, value: { generation: 1, totalRows, counts: { ...COUNTS, ...patch }, review: REVIEW } }
}

/** A promise the test settles when it likes. */
function deferred<T>(): { promise: Promise<T>; resolve: (value: T) => void } {
  let resolve: (value: T) => void = () => {}
  const promise = new Promise<T>((done) => {
    resolve = done
  })
  return { promise, resolve }
}

let walkProgress: (progress: SyncWalkProgress) => void = () => {}
let contentProgress: (progress: SyncContentProgress) => void = () => {}
let cleanup: (() => void) | undefined

beforeEach(() => {
  vi.clearAllMocks()
  primeIpc(ipc)
  ipc.onSyncWalkProgress.mockImplementation((handler: (progress: SyncWalkProgress) => void) => {
    walkProgress = handler
    return Promise.resolve(() => {})
  })
  ipc.onSyncContentProgress.mockImplementation((handler: (progress: SyncContentProgress) => void) => {
    contentProgress = handler
    return Promise.resolve(() => {})
  })
})
afterEach(() => {
  cleanup?.()
  cleanup = undefined
  document.body.innerHTML = ''
})

function mountSlot(): { target: HTMLElement; tool: SyncState } {
  const tool = createSyncState({ request: REQUEST, includeHiddenDefault: false, progressIntervalMs: () => 200 })
  const target = document.createElement('div')
  document.body.appendChild(target)
  const component = mount(SyncStatusSlot, { target, props: { tool } })
  cleanup = () => {
    void unmount(component)
    tool.dispose()
  }
  return { target, tool }
}

const statusText = (target: HTMLElement): string =>
  target.querySelector('[role="status"]')?.textContent.replace(/\s+/g, ' ').trim() ?? ''

describe('SyncStatusSlot', () => {
  it('shows each side’s totals while the walk runs', async () => {
    const walk = deferred<{ ok: true; value: SyncReady }>()
    ipc.syncWaitReady.mockReturnValue(walk.promise)
    const { target, tool } = mountSlot()
    void tool.open()
    await settle()
    expect(tool.phase).toBe('walking')
    expect(statusText(target)).toBe('Reading both folders: 0 items on the left, 0 items on the right')

    walkProgress({ sessionId: 'S', side: 'left', folders: 2, files: 1_200, bytes: 0, unreadable: 0 })
    walkProgress({ sessionId: 'S', side: 'right', folders: 0, files: 1, bytes: 0, unreadable: 0 })
    // Another session's progress isn't this one's.
    walkProgress({ sessionId: 'other', side: 'right', folders: 9, files: 9, bytes: 0, unreadable: 0 })
    await settle()
    expect(statusText(target)).toBe('Reading both folders: 1,202 items on the left, 1 item on the right')
    expect(target.querySelector('.spinner')).not.toBeNull()

    walk.resolve(ready())
    await settle()
  })

  it('offers the content pass as a link, then shows its progress while it runs', async () => {
    ipc.syncWaitReady.mockResolvedValue(ready({ equal: 0, differs: 0, contentPending: 4 }))
    const pass = deferred<{ ok: true; value: SyncReady }>()
    ipc.syncCompareContents.mockReturnValue(pass.promise)
    const { target, tool } = mountSlot()
    await tool.open()
    await settle()

    const link = target.querySelector('button')
    expect(link?.textContent.trim()).toBe('Compare 4 files by content')
    link?.click()
    await settle()
    expect(ipc.syncCompareContents).toHaveBeenCalledWith('S')
    expect(tool.phase).toBe('comparing')
    expect(target.querySelector('.spinner')).not.toBeNull()

    contentProgress({ sessionId: 'S', settled: 1, total: 4, bytes: 0, done: false })
    await settle()
    expect(statusText(target)).toBe('Comparing contents: 1 of 4 pairs')

    pass.resolve(ready())
    await settle()
    expect(statusText(target)).toBe('Both folders match. There’s nothing to synchronize.')
  })

  it('says one file in the singular', async () => {
    ipc.syncWaitReady.mockResolvedValue(ready({ contentPending: 1 }))
    const { target, tool } = mountSlot()
    await tool.open()
    await settle()
    expect(target.querySelector('button')?.textContent.trim()).toBe('Compare 1 file by content')
  })

  it('says both folders match when nothing differs, and nothing while differences stand', async () => {
    ipc.syncWaitReady.mockResolvedValue(ready())
    const { target, tool } = mountSlot()
    await tool.open()
    await settle()
    expect(statusText(target)).toBe('Both folders match. There’s nothing to synchronize.')

    cleanup?.()
    ipc.syncWaitReady.mockResolvedValue(ready({ leftToRight: 2 }))
    const other = mountSlot()
    await other.tool.open()
    await settle()
    expect(statusText(other.target)).toBe('')
  })

  it('says nothing for two empty folders', async () => {
    ipc.syncWaitReady.mockResolvedValue(ready({ equal: 0, duplicates: 0 }, 0))
    const { target, tool } = mountSlot()
    await tool.open()
    await settle()
    expect(statusText(target)).toBe('')
  })

  it('a lasting problem wins over the link, worded and warning-toned', async () => {
    ipc.syncWaitReady.mockResolvedValue(ready({ contentPending: 4 }))
    ipc.syncCompareContents.mockResolvedValue({ ok: false, error: { type: 'busy' } })
    const { target, tool } = mountSlot()
    await tool.open()
    await settle()
    target.querySelector('button')?.click()
    await settle()
    expect(tool.notice).not.toBeNull()
    expect(statusText(target)).toBe('Still comparing. Wait a moment, or press “Stop” first.')
    expect(target.querySelector('.is-problem')).not.toBeNull()
    expect(target.querySelector('button')).toBeNull()
  })
})
