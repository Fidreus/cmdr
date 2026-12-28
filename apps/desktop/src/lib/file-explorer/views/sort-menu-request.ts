/** What a file list header asks its pane for when it opens the native Sort by popup. */

import type { MenuAnchor } from '#lib/tauri-commands/index.js'
import type { SortColumn } from '../types'

export interface SortMenuRequest {
  /** Where the popup opens (viewport CSS px), or `null` for at the pointer (a right-click). */
  anchor: MenuAnchor | null
  /**
   * The column whose header was clicked, which the folder-sort row names ("Always sort this folder by
   * size, descending"). `null` off every header (the row's empty end, a label nothing sorts by).
   */
  column: SortColumn | null
}

/** Opens the popup; resolves when it closes. */
export type OpenSortMenu = (request: SortMenuRequest) => Promise<void>

/** The column whose header `event` landed on, off the `data-sort-column` its header carries. */
export function clickedSortColumn(event: Event): SortColumn | null {
  if (!(event.target instanceof Element)) return null
  const header = event.target.closest<HTMLElement>('[data-sort-column]')
  return (header?.dataset.sortColumn as SortColumn | undefined) ?? null
}
