import { commands, events, type FolderSortPick, type HeaderColumns } from '#lib/ipc/bindings.js'
import type { SortColumn } from '#lib/file-explorer/types.js'
import type { MenuAnchor } from './file-actions'
import { listenEvent, throwIpcError } from './ipc-types'
import { popContextMenu } from './in-page-menus'

export interface HeaderSortMenu {
  /** The pane the menu opens over, which its picks act on. */
  pane: 'left' | 'right'
  /** The column the pane asked for: its date is checked. */
  requested: SortColumn | null
  /** The row that gives the folder its own sort, or drops it; `null` leaves it out. */
  folderSort: FolderSortPick | null
  /** A file pane's Full view: the column checks and "Automatic column widths"; `null` leaves them out. */
  columns: HeaderColumns | null
  /** Where the date button opens it (viewport CSS px); `null` opens it at the pointer, for a right-click. */
  anchor: MenuAnchor | null
}

/**
 * Shows a file list header's popup: the three dates, the folder's own sort, and the columns. Native or
 * in-page by the platform (`popContextMenu`). Resolves once the menu closes (`popup()` blocks in Rust
 * until then); a pick arrives later as `onDateSortMenuPick`, `onFolderSortMenuPick`, or `onFullColumnsPick`.
 */
export async function showHeaderSortMenu(request: HeaderSortMenu): Promise<void> {
  await popContextMenu({ menu: 'headerSort', ...request }, async () => {
    const { pane, requested, folderSort, columns, anchor } = request
    const res = await commands.showHeaderSortMenu(pane, requested, folderSort, columns, anchor)
    if (res.status === 'error') throwIpcError(res.error)
  })
}

/**
 * A date picked from a header's popup, with the pane the menu opened over. Emitted by
 * `on_menu_event` after `popup()` returns, since muda queues the `MenuEvent`.
 */
export const onDateSortMenuPick = listenEvent(() => events.dateSortMenuPick)

/** The header popup's folder-sort row was picked, with the pane the menu opened over. */
export const onFolderSortMenuPick = listenEvent(() => events.folderSortMenuPick)

/** One of the header popup's column rows was picked (a column or automatic widths), with the pane the menu opened over. */
export const onFullColumnsPick = listenEvent(() => events.fullColumnsPick)
