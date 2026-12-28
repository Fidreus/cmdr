/**
 * Tests for the file list header's popup wrapper and its pick events.
 */

import { describe, it, expect, vi, beforeEach } from 'vitest'

vi.mock('#lib/ipc/bindings.js', () => ({
  commands: {
    showHeaderSortMenu: vi.fn(),
  },
  events: {
    dateSortMenuPick: { listen: vi.fn() },
    folderSortMenuPick: { listen: vi.fn() },
    fullColumnsPick: { listen: vi.fn() },
  },
}))

import {
  commands,
  events,
  type DateSortMenuPick,
  type FolderSortMenuPick,
  type FullColumnsPick,
} from '#lib/ipc/bindings.js'
import { showHeaderSortMenu, onDateSortMenuPick, onFolderSortMenuPick, onFullColumnsPick } from './header-sort-menu'

beforeEach(() => {
  vi.clearAllMocks()
})

describe('showHeaderSortMenu', () => {
  it('passes the pane, the requested column, the folder’s sort, the columns, and the anchor through', async () => {
    vi.mocked(commands.showHeaderSortMenu).mockResolvedValueOnce({ status: 'ok', data: null })
    const columns = { autoWidths: true, visible: ['size' as const, 'tags' as const] }
    const folderSort = { kind: 'pin' as const, column: 'size' as const, order: 'descending' as const }
    const anchor = { x: 12, y: 34 }
    await expect(
      showHeaderSortMenu({ pane: 'right', requested: 'added', folderSort, columns, anchor }),
    ).resolves.toBeUndefined()
    expect(commands.showHeaderSortMenu).toHaveBeenCalledWith('right', 'added', folderSort, columns, anchor)
  })

  it('opens at the pointer with no anchor, for a ranked search pane too', async () => {
    vi.mocked(commands.showHeaderSortMenu).mockResolvedValueOnce({ status: 'ok', data: null })
    await showHeaderSortMenu({ pane: 'left', requested: null, folderSort: null, columns: null, anchor: null })
    expect(commands.showHeaderSortMenu).toHaveBeenCalledWith('left', null, null, null, null)
  })

  it('throws the backend error on failure', async () => {
    vi.mocked(commands.showHeaderSortMenu).mockResolvedValueOnce({ status: 'error', error: 'no window' })
    await expect(
      showHeaderSortMenu({ pane: 'left', requested: 'modified', folderSort: null, columns: null, anchor: null }),
    ).rejects.toThrow('no window')
  })
})

describe('onDateSortMenuPick', () => {
  it('hands the pick to the handler and gives back the unlisten', async () => {
    const unlisten = vi.fn()
    let deliver: ((event: { payload: DateSortMenuPick }) => void) | undefined
    vi.mocked(events.dateSortMenuPick.listen).mockImplementation((cb: unknown) => {
      deliver = cb as (event: { payload: DateSortMenuPick }) => void
      return Promise.resolve(unlisten)
    })

    const handler = vi.fn()
    const stop = await onDateSortMenuPick(handler)

    deliver?.({ payload: { pane: 'right', column: 'created' } })
    expect(handler).toHaveBeenCalledExactlyOnceWith({ pane: 'right', column: 'created' })

    stop()
    expect(unlisten).toHaveBeenCalledOnce()
  })
})

describe('onFolderSortMenuPick', () => {
  it('hands the folder-sort pick to the handler', async () => {
    let deliver: ((event: { payload: FolderSortMenuPick }) => void) | undefined
    vi.mocked(events.folderSortMenuPick.listen).mockImplementation((cb: unknown) => {
      deliver = cb as (event: { payload: FolderSortMenuPick }) => void
      return Promise.resolve(vi.fn())
    })

    const handler = vi.fn()
    await onFolderSortMenuPick(handler)

    const payload: FolderSortMenuPick = { pane: 'right', pick: { kind: 'unpin' } }
    deliver?.({ payload })
    expect(handler).toHaveBeenCalledExactlyOnceWith(payload)
  })
})

describe('onFullColumnsPick', () => {
  it('hands the column pick to the handler', async () => {
    let deliver: ((event: { payload: FullColumnsPick }) => void) | undefined
    vi.mocked(events.fullColumnsPick.listen).mockImplementation((cb: unknown) => {
      deliver = cb as (event: { payload: FullColumnsPick }) => void
      return Promise.resolve(vi.fn())
    })

    const handler = vi.fn()
    await onFullColumnsPick(handler)

    const payload: FullColumnsPick = { pane: 'left', pick: { kind: 'toggle', column: 'attributes' } }
    deliver?.({ payload })
    expect(handler).toHaveBeenCalledExactlyOnceWith(payload)
  })
})
