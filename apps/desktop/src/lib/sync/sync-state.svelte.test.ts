/**
 * Synchronize folders' session state: opening walks then adopts the comparison, options and
 * filters reach the backend, a row key sends each row's action (and words a refusal), Start
 * names who started it and keeps Start blocked on a guard refusal, and closing ends the session.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest'
import type { SyncActionChanged, SyncReady, SyncReview, SyncRow } from '#lib/tauri-commands/sync.js'

const { ipc } = vi.hoisted(() => ({
  ipc: {
    syncOpen: vi.fn(),
    syncWaitReady: vi.fn(),
    syncCancel: vi.fn(),
    syncClose: vi.fn(),
    syncGetRows: vi.fn(),
    syncSetExpanded: vi.fn(),
    syncSetFilters: vi.fn(),
    syncSetAction: vi.fn(),
    syncResetAction: vi.fn(),
    syncSetOptions: vi.fn(),
    syncCompareContents: vi.fn(),
    syncSummary: vi.fn(),
    syncStart: vi.fn(),
    onSyncWalkProgress: vi.fn(),
    onSyncContentProgress: vi.fn(),
    getSyncProfiles: vi.fn(),
    saveSyncProfile: vi.fn(),
    deleteSyncProfile: vi.fn(),
    renameSyncProfile: vi.fn(),
    moveSyncProfile: vi.fn(),
  },
}))
vi.mock('#lib/tauri-commands/sync.js', () => ipc)

import { FILTER_DEBOUNCE_MS, actionFor, createSyncState } from './sync-state.svelte'
import type { SyncDialogRequest } from './sync-trigger.svelte'

const group = { files: 0, folders: 0, bytes: 0 }
const review: SyncReview = {
  summary: {
    olderOverwritesNewer: group,
    overwrites: group,
    copiesToRight: { files: 2, folders: 0, bytes: 10 },
    copiesToLeft: group,
    trashLeft: group,
    trashRight: group,
    permanentLeft: group,
    permanentRight: group,
    undecided: 0,
  },
  guards: { refusals: [], warnings: [] },
  deletes: { left: 'trash', right: 'permanent' },
}
const counts = { leftToRight: 2, equal: 1, differs: 0, rightToLeft: 0, duplicates: 1, singles: 2, contentPending: 0 }
const ready = (totalRows = 3): { ok: true; value: SyncReady } => ({
  ok: true,
  value: { generation: 4, totalRows, counts, review },
})

function row(itemId: number, patch: Partial<SyncRow> = {}): SyncRow {
  return {
    itemId,
    depth: 0,
    isFolder: false,
    expanded: false,
    hasChildren: false,
    name: `file_${String(itemId)}.txt`,
    left: { name: `file_${String(itemId)}.txt`, size: 5, mtime: 1_700_000_000, kind: 'file', holdsUnlisted: false },
    right: null,
    verdict: 'leftOnly',
    action: 'copyToRight',
    defaultAction: 'copyToRight',
    userChanged: false,
    isUndecided: false,
    choices: [patch.action ?? 'copyToRight', 'skip'],
    undecidedReason: null,
    ...patch,
  }
}

/** `sync_set_action`'s answer: no switch unless asked. */
function changedAnswer(patch: Partial<SyncActionChanged> = {}): SyncActionChanged {
  return { changed: { from: 0, to: 1 }, totalRows: 3, generation: 4, mode: 'bothWays', modeChanged: false, ...patch }
}

const request: SyncDialogRequest = {
  left: { volumeId: 'root', path: '/tmp/test_left' },
  right: { volumeId: 'root', path: '/tmp/test_right' },
  initiator: 'user',
  guard: false,
}

function make(over: Partial<SyncDialogRequest> = {}) {
  return createSyncState({
    request: { ...request, ...over },
    includeHiddenDefault: false,
    progressIntervalMs: () => 200,
  })
}

async function settle(): Promise<void> {
  for (let i = 0; i < 12; i++) await Promise.resolve()
}

describe('createSyncState', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    vi.useRealTimers()
    ipc.onSyncWalkProgress.mockResolvedValue(() => {})
    ipc.onSyncContentProgress.mockResolvedValue(() => {})
    ipc.syncOpen.mockResolvedValue({ ok: true, value: { sessionId: 's1' } })
    ipc.syncWaitReady.mockResolvedValue(ready())
    ipc.syncGetRows.mockResolvedValue({
      ok: true,
      value: { generation: 4, totalRows: 3, rows: [row(0), row(1), row(2)] },
    })
    ipc.syncSummary.mockResolvedValue({ ok: true, value: review })
    ipc.syncCancel.mockResolvedValue({ ok: true, value: false })
    ipc.syncClose.mockResolvedValue(true)
    ipc.getSyncProfiles.mockResolvedValue([])
  })

  it('opens compare-only on the two folders with the default options, then adopts the comparison', async () => {
    const tool = make()
    await tool.open()
    expect(ipc.syncOpen).toHaveBeenCalledWith(request.left, request.right, 'compareOnly', {
      by: 'dateAndSize',
      toleranceSecs: 2,
      ignoreHourShift: false,
      timeOffsetSecs: 0,
      subfolders: true,
      includeHidden: false,
      filter: { include: [], exclude: [] },
    })
    expect(tool.phase).toBe('ready')
    expect(tool.counts).toEqual(counts)
    expect(tool.grid.count).toBe(3)
    expect(tool.review).toEqual(review)
  })

  it('merges a tool’s partial options over the defaults', async () => {
    const tool = make({ mode: 'mirrorRight', options: { by: 'sizeOnly', filter: { include: ['*.txt'] } } })
    await tool.open()
    expect(ipc.syncOpen).toHaveBeenCalledWith(
      request.left,
      request.right,
      'mirrorRight',
      expect.objectContaining({ by: 'sizeOnly', subfolders: true, filter: { include: ['*.txt'], exclude: [] } }),
    )
    expect(tool.filterText).toBe('*.txt')
  })

  it('shows a side it can’t read in the list’s place', async () => {
    ipc.syncWaitReady.mockResolvedValue({
      ok: false,
      error: { type: 'rootUnreadable', side: 'right', error: { type: 'notFound' } },
    })
    const tool = make()
    await tool.open()
    expect(tool.phase).toBe('failed')
    expect(tool.failure?.type).toBe('rootUnreadable')
  })

  it('sends a changed option at once, and the filter field after it rests', async () => {
    vi.useFakeTimers()
    ipc.syncSetOptions.mockResolvedValue(ready())
    const tool = make()
    await tool.open()
    tool.setOptions({ by: 'sizeOnly' })
    await settle()
    expect(ipc.syncSetOptions).toHaveBeenLastCalledWith(
      's1',
      'compareOnly',
      expect.objectContaining({ by: 'sizeOnly' }),
    )
    tool.setFilterText('*.jpg | *.tmp')
    expect(ipc.syncSetOptions).toHaveBeenCalledTimes(1)
    vi.advanceTimersByTime(FILTER_DEBOUNCE_MS)
    await settle()
    expect(ipc.syncSetOptions).toHaveBeenLastCalledWith(
      's1',
      'compareOnly',
      expect.objectContaining({ filter: { include: ['*.jpg'], exclude: ['*.tmp'] } }),
    )
  })

  it('runs the content pass by itself when comparing by content', async () => {
    ipc.syncWaitReady.mockResolvedValue({
      ok: true,
      value: { totalRows: 3, counts: { ...counts, contentPending: 4 }, review },
    })
    ipc.syncCompareContents.mockResolvedValue(ready())
    const tool = make({ options: { by: 'content' } })
    await tool.open()
    expect(ipc.syncCompareContents).toHaveBeenCalledWith('s1')
    expect(tool.phase).toBe('ready')
  })

  it('toggles a show filter through the backend, which answers the new size', async () => {
    ipc.syncSetFilters.mockResolvedValue({ ok: true, value: { totalRows: 1, counts } })
    const tool = make()
    await tool.open()
    await tool.toggleFilter('equal')
    expect(ipc.syncSetFilters).toHaveBeenCalledWith('s1', expect.objectContaining({ equal: false, leftToRight: true }))
    expect(tool.grid.count).toBe(1)
  })

  it('sets a row key’s action on every selected row and refreshes the review', async () => {
    ipc.syncSetAction.mockResolvedValue({ ok: true, value: changedAnswer() })
    const tool = make({ mode: 'bothWays' })
    await tool.open()
    tool.grid.setCursor(0)
    tool.grid.extend(1)
    const outcome = await tool.act('skip')
    expect(ipc.syncSetAction.mock.calls).toEqual([
      ['s1', 4, 0, 'skip'],
      ['s1', 4, 1, 'skip'],
    ])
    expect(outcome).toEqual({ applied: 2, action: 'skip', refusal: null, switched: null })
    expect(ipc.syncSummary).toHaveBeenCalled()
    expect(tool.edited).toBe(true)
  })

  it('cycles the cursor row to its next choice, and the selection with a clicked row', async () => {
    ipc.syncSetAction.mockResolvedValue({ ok: true, value: changedAnswer() })
    const tool = make({ mode: 'bothWays' })
    await tool.open()
    tool.grid.setCursor(1)
    expect(await tool.act('cycle')).toEqual({ applied: 1, action: 'skip', refusal: null, switched: null })
    expect(ipc.syncSetAction.mock.calls).toEqual([['s1', 4, 1, 'skip']])

    ipc.syncSetAction.mockClear()
    tool.grid.setCursor(0)
    tool.grid.extend(1)
    tool.grid.extend(1)
    // A click on row 2's arrow: every selected row takes row 2's next choice.
    await tool.act('cycle', 2)
    expect(ipc.syncSetAction.mock.calls).toEqual([
      ['s1', 4, 0, 'skip'],
      ['s1', 4, 1, 'skip'],
      ['s1', 4, 2, 'skip'],
    ])
  })

  it('cycles back to the plan as a reset', async () => {
    ipc.syncGetRows.mockResolvedValue({
      ok: true,
      value: {
        generation: 4,
        totalRows: 1,
        rows: [row(0, { action: 'skip', userChanged: true, choices: ['skip', 'copyToRight'] })],
      },
    })
    ipc.syncResetAction.mockResolvedValue({ ok: true, value: changedAnswer() })
    const tool = make({ mode: 'bothWays' })
    await tool.open()
    const outcome = await tool.act('cycle')
    expect(ipc.syncResetAction).toHaveBeenCalledWith('s1', 4, 0)
    expect(ipc.syncSetAction).not.toHaveBeenCalled()
    expect(outcome.action).toBeNull()
  })

  it('follows a mode the backend switched to, sends the rest under its generation, and says so', async () => {
    ipc.syncGetRows.mockResolvedValue({
      ok: true,
      value: {
        generation: 4,
        totalRows: 2,
        rows: [0, 1].map((id) =>
          row(id, { action: 'nothing', defaultAction: 'nothing', choices: ['nothing', 'copyToRight'] }),
        ),
      },
    })
    ipc.syncSetAction
      .mockResolvedValueOnce({
        ok: true,
        value: changedAnswer({ generation: 5, mode: 'updateRight', modeChanged: true }),
      })
      .mockResolvedValueOnce({ ok: true, value: changedAnswer({ generation: 5, mode: 'updateRight' }) })
    ipc.syncWaitReady.mockResolvedValue(ready(2))
    const tool = make()
    await tool.open()
    expect(tool.mode).toBe('compareOnly')
    tool.grid.selectAll()
    const outcome = await tool.act('copyToRight')
    expect(ipc.syncSetAction.mock.calls).toEqual([
      ['s1', 4, 0, 'copyToRight'],
      ['s1', 5, 1, 'copyToRight'],
    ])
    expect(tool.mode).toBe('updateRight')
    expect(ipc.syncSetOptions).not.toHaveBeenCalled()
    expect(outcome.switched).toBe('Switched to Update →. 2 files to copy.')
    expect(tool.modeNote).toBe(outcome.switched)
    expect(tool.notice).toBeNull()
  })

  it('words a switch that would undo the person’s own changes', async () => {
    ipc.syncSetAction.mockResolvedValue({
      ok: false,
      error: {
        type: 'actionRefused',
        refusal: { type: 'modeConflictsWithYourChoices', mode: 'mirrorRight', action: 'copyToLeft' },
      },
    })
    const tool = make({ mode: 'bothWays' })
    await tool.open()
    const outcome = await tool.act('delete')
    expect(outcome.refusal).toBe('Mirror → can’t keep your copies to the left. Change those first.')
    expect(tool.mode).toBe('bothWays')
  })

  it('words a refused action and keeps the row', async () => {
    ipc.syncSetAction.mockResolvedValue({
      ok: false,
      error: { type: 'actionRefused', refusal: { type: 'sideNotWritten', side: 'left' } },
    })
    const tool = make({ mode: 'mirrorRight' })
    await tool.open()
    const outcome = await tool.act('copyToLeft')
    expect(outcome.applied).toBe(0)
    expect(outcome.refusal).toBe('This mode never changes the left folder.')
    expect(tool.notice).toBe('This mode never changes the left folder.')
  })

  it('stops a change to several rows on a stale answer, rereads the rows, and says why', async () => {
    ipc.syncSetAction.mockResolvedValue({ ok: false, error: { type: 'staleRows' } })
    ipc.syncSetFilters.mockResolvedValue({ ok: true, value: { totalRows: 3, counts } })
    const tool = make({ mode: 'bothWays' })
    await tool.open()
    tool.grid.setCursor(0)
    tool.grid.extend(1)
    tool.grid.extend(1)
    const outcome = await tool.act('skip')
    expect(ipc.syncSetAction.mock.calls).toEqual([['s1', 4, 0, 'skip']])
    expect(outcome.applied).toBe(0)
    expect(tool.notice).toBe(
      'The list changed while that was being applied, so Cmdr stopped there. Check the rows and try again.',
    )
    expect(ipc.syncSetFilters).toHaveBeenCalled()
    expect(ipc.syncSummary).toHaveBeenCalled()
  })

  it('shows the new review instead of starting when it changed since it was shown', async () => {
    const changed: SyncReview = { ...review, deletes: { left: 'trash', right: 'keepInDatedFolder' } }
    ipc.syncStart.mockResolvedValue({ ok: false, error: { type: 'reviewChanged', review: changed } })
    const tool = make({ mode: 'mirrorRight' })
    await tool.open()
    await tool.goToReview()
    expect(await tool.start()).toBeNull()
    expect(tool.step).toBe('review')
    expect(tool.review).toEqual(changed)
    expect(tool.notice).toContain('Something changed since you opened this review')
  })

  it('deletes on the side that has the entry, and on the right in a mirror', () => {
    expect(actionFor('delete', row(0), 'bothWays')).toBe('deleteLeft')
    expect(actionFor('delete', row(0, { left: null, right: row(0).left }), 'bothWays')).toBe('deleteRight')
    expect(actionFor('delete', row(0, { right: row(0).left }), 'mirrorRight')).toBe('deleteRight')
    expect(actionFor('reverse', row(0), 'bothWays')).toBe('copyToLeft')
    expect(actionFor('reverse', row(0, { action: 'deleteRight' }), 'mirrorRight')).toBe('copyToLeft')
    expect(actionFor('reverse', row(0, { action: 'nothing' }), 'bothWays')).toBeNull()
  })

  it('opens the review only outside compare-only', async () => {
    const compareOnly = make()
    await compareOnly.open()
    await compareOnly.goToReview()
    expect(compareOnly.step).toBe('grid')
    const mirror = make({ mode: 'mirrorRight' })
    await mirror.open()
    await mirror.goToReview()
    expect(mirror.step).toBe('review')
  })

  it('keeps Start refused with the guards’ reasons', async () => {
    ipc.syncStart.mockResolvedValue({
      ok: false,
      error: { type: 'guardRefused', refusals: [{ type: 'emptySideWouldMirror', side: 'left' }] },
    })
    const tool = make({ mode: 'mirrorRight' })
    await tool.open()
    await tool.goToReview()
    expect(await tool.start()).toBeNull()
    expect(tool.review?.guards.refusals).toEqual([{ type: 'emptySideWouldMirror', side: 'left' }])
    expect(tool.notice).toContain('is empty')
  })

  it('starts as the person, or as an edited agent proposal', async () => {
    const started = { operationId: 'op-1', partOperationIds: [], changedSinceComparison: 0, heldBack: 0 }
    ipc.syncStart.mockResolvedValue({ ok: true, value: started })
    ipc.syncSetAction.mockResolvedValue({ ok: true, value: changedAnswer() })
    const person = make({ mode: 'mirrorRight' })
    await person.open()
    expect(await person.start()).toEqual(started)
    expect(ipc.syncStart).toHaveBeenLastCalledWith('s1', 'user', 200)

    const agent = make({ mode: 'mirrorRight', initiator: 'agent', guard: true })
    await agent.open()
    await agent.start()
    expect(ipc.syncStart).toHaveBeenLastCalledWith('s1', 'agent', 200)
    await agent.act('skip')
    await agent.start()
    expect(ipc.syncStart).toHaveBeenLastCalledWith('s1', 'agentEdited', 200)
  })

  it('ends the session on close, cancelling first', async () => {
    const tool = make()
    await tool.open()
    tool.dispose()
    await settle()
    expect(ipc.syncCancel).toHaveBeenCalledWith('s1')
    expect(ipc.syncClose).toHaveBeenCalledWith('s1')
  })

  it('closes a session that lands after the dialog closed', async () => {
    let answer: (value: unknown) => void = () => {}
    ipc.syncOpen.mockReturnValue(new Promise((resolve) => (answer = resolve)))
    const tool = make()
    const opening = tool.open()
    tool.dispose()
    answer({ ok: true, value: { sessionId: 'late' } })
    await opening
    expect(ipc.syncClose).toHaveBeenCalledWith('late')
    expect(ipc.syncWaitReady).not.toHaveBeenCalled()
  })

  it('builds a row’s path from the folders above it, per side', async () => {
    ipc.syncGetRows.mockResolvedValue({
      ok: true,
      value: {
        generation: 4,
        totalRows: 3,
        rows: [
          row(0, {
            isFolder: true,
            name: 'docs',
            left: { name: 'docs', size: null, mtime: null, kind: 'dir', holdsUnlisted: false },
            right: { name: 'Docs', size: null, mtime: null, kind: 'dir', holdsUnlisted: false },
          }),
          row(1, {
            depth: 1,
            name: 'a.txt',
            left: { name: 'a.txt', size: 1, mtime: 1, kind: 'file', holdsUnlisted: false },
            right: { name: 'A.txt', size: 1, mtime: 1, kind: 'file', holdsUnlisted: false },
          }),
          row(2, { depth: 0 }),
        ],
      },
    })
    const tool = make()
    await tool.open()
    expect(await tool.pathOf(1, 'left')).toBe('/tmp/test_left/docs/a.txt')
    expect(await tool.pathOf(1, 'right')).toBe('/tmp/test_right/Docs/A.txt')
    expect(await tool.pathOf(0, 'left')).toBeNull()
    expect(await tool.pathOf(2, 'right')).toBeNull()
  })

  it('hands Compare by content a file pair’s two paths, each with its own side’s volume and spelling', async () => {
    ipc.syncGetRows.mockResolvedValue({
      ok: true,
      value: {
        generation: 4,
        totalRows: 3,
        rows: [
          row(0, {
            isFolder: true,
            name: 'docs',
            left: { name: 'docs', size: null, mtime: null, kind: 'dir', holdsUnlisted: false },
            right: { name: 'Docs', size: null, mtime: null, kind: 'dir', holdsUnlisted: false },
          }),
          row(1, {
            depth: 1,
            name: 'a.txt',
            left: { name: 'a.txt', size: 1, mtime: 1, kind: 'file', holdsUnlisted: false },
            right: { name: 'A.txt', size: 2, mtime: 1, kind: 'file', holdsUnlisted: false },
          }),
          row(2, { depth: 0 }),
        ],
      },
    })
    const tool = make({ right: { volumeId: 'smb-testnas.local', path: '/backup' } })
    await tool.open()
    expect(await tool.compareInputsOf(1)).toEqual({
      left: { path: '/tmp/test_left/docs/a.txt', volumeId: 'root' },
      right: { path: '/backup/Docs/A.txt', volumeId: 'smb-testnas.local' },
    })
    // A folder pair, and a file on one side only, have nothing to compare.
    expect(await tool.compareInputsOf(0)).toBeNull()
    expect(await tool.compareInputsOf(2)).toBeNull()
  })
})
