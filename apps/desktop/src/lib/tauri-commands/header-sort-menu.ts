import { commands, events, type HeaderColumns } from '#lib/ipc/bindings.js'
import type { SortColumn } from '#lib/file-explorer/types.js'
import type { MenuAnchor } from './file-actions'
import { listenEvent, throwIpcError } from './ipc-types'
import { popContextMenu } from './in-page-menus'

/**
 * Shows a file list header's native popup over `pane`: Date modified, Date created, and Date
 * added, `requested` checked, then, where `columns` isn't `null` (a file pane's Full view), the
 * four column checks and "Automatic column widths" in that state. `anchor` is where the chevron
 * opens it (viewport CSS px); `null` opens it at the pointer, for a right-click. Native or in-page
 * by the platform (`popContextMenu`). Resolves once the menu closes (`popup()` blocks in Rust until
 * then); a pick arrives later as `onDateSortMenuPick` or `onFullColumnsPick`.
 */
export async function showHeaderSortMenu(
  pane: 'left' | 'right',
  requested: SortColumn | null,
  columns: HeaderColumns | null,
  anchor: MenuAnchor | null,
): Promise<void> {
  await popContextMenu({ menu: 'headerSort', pane, requested, columns, anchor }, async () => {
    const res = await commands.showHeaderSortMenu(pane, requested, columns, anchor)
    if (res.status === 'error') throwIpcError(res.error)
  })
}

/**
 * A date picked from a header's popup, with the pane the menu opened over. Emitted by
 * `on_menu_event` after `popup()` returns, since muda queues the `MenuEvent`.
 */
export const onDateSortMenuPick = listenEvent(() => events.dateSortMenuPick)

/** One of the header popup's column rows was picked (a column or automatic widths), with the pane the menu opened over. */
export const onFullColumnsPick = listenEvent(() => events.fullColumnsPick)
