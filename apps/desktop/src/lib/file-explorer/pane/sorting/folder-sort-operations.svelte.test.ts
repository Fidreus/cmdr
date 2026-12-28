/**
 * Pinning a folder's sort through `sort-operations.ts` (#713), over the real pins and real pane
 * accessors: what the rows are re-sorted to, what the tab keeps, and the other pane following.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest'
import type { FilePaneAPI } from '../types'
import type { ResortResult, SortColumn, SortOrder } from '../../types'
import type { PaneSelection } from '#lib/ipc/bindings.js'

const { resort, showMenu, toast, sizeLimit } = vi.hoisted(() => ({
  resort: vi.fn<(listingId: string, column: SortColumn, order: SortOrder) => Promise<ResortResult>>(),
  showMenu: vi.fn<(menu: { folderSort: unknown }) => Promise<void>>(),
  toast: vi.fn(),
  sizeLimit: vi.fn<() => number | null>(),
}))

vi.mock('#lib/tauri-commands/index.js', async (importOriginal) => ({
  ...(await importOriginal<typeof import('#lib/tauri-commands/index.js')>()),
  resortListing: resort,
  showHeaderSortMenu: showMenu,
  getHomeFolder: () => Promise.resolve('/Users/test_user_1'),
}))
vi.mock('#lib/app-status-store.js', async (importOriginal) => ({
  ...(await importOriginal<typeof import('#lib/app-status-store.js')>()),
  loadFolderSortPins: () => Promise.resolve([]),
  saveFolderSortPins: () => Promise.resolve(),
}))
vi.mock('../../git/commit-count-fill', () => ({ commitSizeSortLimit: sizeLimit }))
vi.mock('#lib/ui/toast/index.js', () => ({ addToastForPane: toast }))
vi.mock('#lib/stores/volume-store.svelte.js', () => ({ getVolumes: () => [] }))

import { createPaneAccessors } from '../pane-accessors.svelte'
import { explorerState, _resetForTesting as resetExplorer } from '../explorer-state.svelte'
import { createTabManager, getActiveTab } from '../../tabs/tab-state-manager.svelte'
import { createInitialTabState } from '../../tabs/tab-operations'
import { createPaneRowState } from '../listing/pane-row-state'
import { createSortHold } from './sort-hold.svelte'
import { createSortOperations } from './sort-operations'
import {
  _resetForTesting as resetPins,
  folderSortPin,
  initFolderSortPins,
  pinFolderSort,
} from './folder-sort-pins.svelte'

type Side = 'left' | 'right'
const SHARED = { volumeId: 'root', path: '/shared' }
const BY_NAME = { sortBy: 'name', sortOrder: 'ascending' }
const BY_SIZE = { sortBy: 'size', sortOrder: 'descending' }

function paneRef(side: Side): FilePaneAPI {
  const rows = createPaneRowState({
    getListingId: () => `listing-${side}`,
    getLoading: () => false,
    getOperationActive: () => false,
    getIncludeHidden: () => false,
  })
  rows.initialize()
  const hold = createSortHold({ subscribe: () => Promise.resolve(() => {}) })
  const ref = {
    cancelRename: vi.fn(),
    clearJumpState: vi.fn(),
    getListingId: () => `listing-${side}`,
    getCurrentPath: () => getActiveTab(explorerState.getTabMgr(side)).path,
    getFilenameUnderCursor: () => 'cursor.txt',
    getMirrorSelection: (): PaneSelection => ({ kind: 'rows', indices: [] }),
    hasParentEntry: () => false,
    getRowState: () => rows,
    getSortHold: () => hold,
    applyRowResult: vi.fn(),
    refreshView: vi.fn(),
  }
  return ref as unknown as FilePaneAPI
}

/** Both panes sorted by name; the left has focus. */
async function setup(paths: Record<Side, string>) {
  resetExplorer()
  resetPins()
  await initFolderSortPins()
  for (const side of ['left', 'right'] as const) {
    explorerState.setTabMgr(side, createTabManager(createInitialTabState(paths[side], 'root')))
  }
  const refs = { left: paneRef('left'), right: paneRef('right') }
  const accessors = createPaneAccessors(refs)
  const ops = createSortOperations({
    getPaneRef: (pane) => refs[pane],
    getPaneSort: accessors.getPaneSort,
    getTabSort: accessors.getTabSort,
    getPaneLocation: (pane) => ({ volumeId: accessors.getPaneVolumeId(pane), path: accessors.getPanePath(pane) }),
    setPaneSort: accessors.setPaneSort,
    getShowHiddenFiles: () => false,
    getFocusedPane: () => explorerState.getFocusedPane(),
  })
  return { ops, accessors }
}

/** Each re-sort as pane, column, and direction. */
const resorts = () => resort.mock.calls.map(([id, column, order]) => [id.replace('listing-', ''), column, order])

beforeEach(() => {
  vi.clearAllMocks()
  sizeLimit.mockReturnValue(null)
  showMenu.mockResolvedValue(undefined)
  resort.mockImplementation((_id, column) =>
    Promise.resolve({
      newCursorIndex: null,
      newSelection: null,
      sequence: 1,
      totalCount: 3,
      hiddenCount: 0,
      effectiveSortBy: column,
    }),
  )
})

describe('pinning', () => {
  it('sorts the rows, keeps the sort with the folder, and leaves the tab’s own alone', async () => {
    const { ops, accessors } = await setup({ left: '/shared', right: '/other' })
    await ops.applyFolderSortPick('left', { kind: 'pin', column: 'size', order: 'descending' })

    expect(resorts()).toEqual([['left', 'size', 'descending']])
    expect(folderSortPin(SHARED)).toEqual(BY_SIZE)
    expect(accessors.getPaneSort('left')).toEqual(BY_SIZE)
    expect(accessors.getTabSort('left')).toEqual(BY_NAME)
  })

  it('moves no rows that are in that order already', async () => {
    const { ops } = await setup({ left: '/shared', right: '/other' })
    await ops.toggleFolderSortPin()
    expect(resort).not.toHaveBeenCalled()
    expect(folderSortPin(SHARED)).toEqual(BY_NAME)
  })

  it('goes back to the tab’s sort when dropped', async () => {
    const { ops } = await setup({ left: '/shared', right: '/other' })
    pinFolderSort(SHARED, { sortBy: 'size', sortOrder: 'descending' })
    await ops.toggleFolderSortPin()
    expect(resorts()).toEqual([['left', 'name', 'ascending']])
    expect(folderSortPin(SHARED)).toBeNull()
  })

  it('changes the folder’s sort, not the tab’s, on a header click there', async () => {
    const { ops, accessors } = await setup({ left: '/shared', right: '/other' })
    pinFolderSort(SHARED, { sortBy: 'size', sortOrder: 'descending' })
    await ops.handleSortChange('left', 'size')
    expect(folderSortPin(SHARED)).toEqual({ sortBy: 'size', sortOrder: 'ascending' })
    expect(accessors.getTabSort('left')).toEqual(BY_NAME)
  })

  it('pins nothing where the rows wouldn’t sort', async () => {
    const { ops } = await setup({ left: '/shared', right: '/other' })
    sizeLimit.mockReturnValue(1000)
    await ops.applyFolderSortPick('left', { kind: 'pin', column: 'size', order: 'descending' })
    expect(folderSortPin(SHARED)).toBeNull()
  })

  it('says so where there’s no folder', async () => {
    const { ops } = await setup({ left: 'search-results://sr-1', right: '/other' })
    getActiveTab(explorerState.getTabMgr('left')).volumeId = 'search-results'
    await ops.toggleFolderSortPin()
    expect(toast).toHaveBeenCalledExactlyOnceWith('left', expect.stringContaining('no folder here'), { level: 'info' })
  })
})

describe('the other pane', () => {
  it('follows a pin, a change to it, and its end while it shows the same folder', async () => {
    const { ops } = await setup({ left: '/shared', right: '/shared' })
    await ops.applyFolderSortPick('left', { kind: 'pin', column: 'size', order: 'descending' })
    await ops.handleSortChange('left', 'size')
    await ops.applyFolderSortPick('right', { kind: 'unpin' })
    expect(resorts()).toEqual([
      ['left', 'size', 'descending'],
      ['right', 'size', 'descending'],
      ['left', 'size', 'ascending'],
      ['right', 'size', 'ascending'],
      ['right', 'name', 'ascending'],
      ['left', 'name', 'ascending'],
    ])
  })

  it('keeps its own sort in a folder without one', async () => {
    const { ops } = await setup({ left: '/shared', right: '/shared' })
    await ops.handleSortChange('left', 'size')
    expect(resorts()).toEqual([['left', 'size', 'descending']])
  })
})

describe('what the header menu offers', () => {
  async function offer(clicked: SortColumn | null, pinned = false) {
    const { ops } = await setup({ left: '/shared', right: '/other' })
    if (pinned) pinFolderSort(SHARED, { sortBy: 'size', sortOrder: 'ascending' })
    await ops.openHeaderSortMenu('left', { anchor: null, column: clicked })
    return showMenu.mock.calls[0][0].folderSort
  }

  it('offers the clicked column, in its default direction', async () => {
    expect(await offer('size')).toEqual({ kind: 'pin', column: 'size', order: 'descending' })
  })

  it('offers the sorted column in the direction it’s in, off every header too', async () => {
    expect(await offer(null)).toEqual({ kind: 'pin', column: 'name', order: 'ascending' })
  })

  it('offers the way back on the pinned column, and another pin on the others', async () => {
    expect(await offer('size', true)).toEqual({ kind: 'unpin' })
    showMenu.mockClear()
    expect(await offer('name', true)).toEqual({ kind: 'pin', column: 'name', order: 'ascending' })
  })
})
