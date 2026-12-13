import type { SortColumn, SortOrder } from '../../types'
import { defaultSortOrders } from '../../types'
import type { PaneSelection } from '#lib/ipc/bindings.js'
import { toBackendSelection } from '../../selection/backend-selection'
import type { FilePaneAPI } from '../types'

/** Determines the new sort order when clicking a column header. */
export function getNewSortOrder(newColumn: SortColumn, currentColumn: SortColumn, currentOrder: SortOrder): SortOrder {
  if (newColumn === currentColumn) {
    return currentOrder === 'ascending' ? 'descending' : 'ascending'
  }
  return defaultSortOrders[newColumn]
}

/** What a re-sort or the hidden-files toggle sends: the cursor's name and the selection in backend rows. */
export interface SortState {
  cursorFilename: string | undefined
  /**
   * The selection in BACKEND rows, in the shape `IndexSelection.toMirror()` chose: ⌘A plus some
   * deselections is a range and its exceptions, never every row. `undefined` with no pane.
   */
  backendSelection: PaneSelection | undefined
  hasParent: boolean
}

/** Collects current sort-relevant state from a pane ref, with the selection in backend rows. */
export function collectSortState(paneRef: FilePaneAPI | undefined): SortState {
  const hasParent = paneRef?.hasParentEntry() ?? false
  const mirror = paneRef?.getMirrorSelection()
  return {
    cursorFilename: paneRef?.getFilenameUnderCursor(),
    backendSelection: mirror ? toBackendSelection(mirror, hasParent) : undefined,
    hasParent,
  }
}
