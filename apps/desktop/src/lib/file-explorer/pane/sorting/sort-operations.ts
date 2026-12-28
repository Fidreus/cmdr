/**
 * Sort orchestration for the two panes: column-click cycling, order toggles, the
 * atomic MCP set, and the re-sort-both-panes hook the directory-sort-mode effect
 * drives. Lifted out of `DualPaneExplorer` so the component keeps only the
 * one-line `export` delegates plus the reactive `$effect` that calls
 * `resortPaneWithCurrentSort` when the sort mode changes (that stays component
 * wiring — a reactive read + init gate, not logic).
 *
 * The pure helpers stay in `sorting-handlers.ts` (`getNewSortOrder`,
 * `collectSortState`); this factory is the IPC-touching
 * orchestration over them, in the `clipboard-operations` / `file-operation-commands`
 * factory shape: pass a `SortOperationsDeps` of live store reads/writes, get back
 * the command bodies.
 */

import { resortListing, showHeaderSortMenu, type Location } from '#lib/tauri-commands/index.js'
import type { FolderSortPick, HeaderColumns } from '#lib/ipc/bindings.js'
import { getDirectorySortMode } from '#lib/settings/reactive-settings.svelte.js'
import { getSnapshot, snapshotIdFromPanePath } from '#lib/search/snapshot-store.svelte.js'
import { nextSnapshotSort, sortSnapshot } from '#lib/search/snapshot-sort.svelte.js'
import type { SortColumn, SortOrder } from '../../types'
import { defaultSortOrders } from '../../types'
import type { FilePaneAPI } from '../types'
import { getNewSortOrder, collectSortState } from './sorting-handlers'
import { commitSizeSortLimit } from '../../git/commit-count-fill'
import { addToastForPane } from '#lib/ui/toast/index.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { formatInteger } from '#lib/intl/number-format.js'
import { sortFallbackMessage } from './sort-fallback'
import type { SortMenuRequest } from '../../views/sort-menu-request'
import {
  canPinFolderSort,
  folderSortPin,
  isSameFolder,
  pinFolderSort,
  unpinFolderSort,
  type PaneSort,
} from './folder-sort-pins.svelte'

export interface SortOperationsDeps {
  getPaneRef: (pane: 'left' | 'right') => FilePaneAPI | undefined
  /** What the pane shows: its folder's own sort where it has one, else its tab's. */
  getPaneSort: (pane: 'left' | 'right') => PaneSort
  /** The tab's own sort, which the pane goes back to when its folder's is dropped. */
  getTabSort: (pane: 'left' | 'right') => PaneSort
  /** The folder the pane shows. */
  getPaneLocation: (pane: 'left' | 'right') => Location
  /** Moves the sort `getPaneSort` answers: the folder's own where it has one, else the tab's. */
  setPaneSort: (pane: 'left' | 'right', sortBy: SortColumn, sortOrder: SortOrder) => void
  getShowHiddenFiles: () => boolean
  getFocusedPane: () => 'left' | 'right'
  /**
   * The pane's Full-view column state (visible columns and "Automatic column widths") where its
   * columns are the user's to set (a file pane's Full view), else `null`: the header popup shows its
   * column rows only then.
   */
  getHeaderColumns?: (pane: 'left' | 'right') => HeaderColumns | null
}

export interface SortOperations {
  /** Column-header click: cycles order on the same column, applies the column's
   *  default order on a new column, re-sorts, and commits the new sort to the
   *  store (persistence reacts). Cancels rename + type-to-jump first (a re-sort
   *  invalidates the listing's index space). */
  handleSortChange: (pane: 'left' | 'right', newColumn: SortColumn) => Promise<void>
  /** Re-sorts one pane in place with its current column/order but the current
   *  `directorySortMode`. Driven by the component's sort-mode `$effect`. */
  resortPaneWithCurrentSort: (pane: 'left' | 'right') => Promise<void>
  /** Sets column + order atomically for a pane (MCP `sort`, race-free). */
  setSort: (column: SortColumn, order: 'asc' | 'desc', pane: 'left' | 'right') => Promise<void>
  /** Sets the sort column for a pane (defaults to focused). Palette entry. */
  setSortColumn: (column: SortColumn, pane?: 'left' | 'right') => void
  /** Sets the sort order for a pane (defaults to focused). Palette entry. */
  setSortOrder: (order: 'asc' | 'desc' | 'toggle', pane?: 'left' | 'right') => void
  /** Opens the header's native popup over `pane`, its requested column checked, offering the clicked
   *  column as the folder's own sort. Resolves when the menu closes; a sort pick comes back through
   *  `pickSortColumn`, the folder's own sort through `applyFolderSortPick`. */
  openHeaderSortMenu: (pane: 'left' | 'right', request: SortMenuRequest) => Promise<void>
  /** A Sort by popup pick: sorts `pane` by `column` at its default order, or does nothing
   *  when that's the column the pane already asked for (the checked item). */
  pickSortColumn: (pane: 'left' | 'right', column: SortColumn) => Promise<void>
  /** Gives the folder `pane` shows the picked sort as its own, or drops the one it has. */
  applyFolderSortPick: (pane: 'left' | 'right', pick: FolderSortPick) => Promise<void>
  /** "Always sort this folder like this" and its way back: pins the sort the focused pane shows, or
   *  drops the folder's own. Says so where there's no folder to pin. */
  toggleFolderSortPin: () => Promise<void>
}

export function createSortOperations(deps: SortOperationsDeps): SortOperations {
  /**
   * Says why the rows follow Modified when the user picks a sort COLUMN that lands
   * in a fallback. Only then: an order flip of the column already shown, a re-sort
   * they didn't start (a settings flip), or landing in a folder already sorted that
   * way stays quiet, the column header's glyph telling the rest. The toast stack's
   * own live region speaks it, so ❌ no `announce` beside it (it would read twice).
   */
  function sayWhyFallback(
    pane: 'left' | 'right',
    sort: { previous: SortColumn | null; requested: SortColumn; effective: SortColumn },
  ): void {
    if (sort.requested === sort.previous) return
    const message = sortFallbackMessage(sort.requested, sort.effective)
    if (message !== null) addToastForPane(pane, message, { level: 'info' })
  }

  /** Sorts a snapshot pane, saying why when a newly picked column falls back. */
  async function sortSnapshotPane(
    pane: 'left' | 'right',
    snapshotId: string,
    sort: { column: SortColumn; order: SortOrder } | null,
  ): Promise<void> {
    const previous = getSnapshot(snapshotId)?.sort?.column ?? null
    const applied = await sortSnapshot(snapshotId, sort)
    if (applied) sayWhyFallback(pane, { previous, requested: applied.column, effective: applied.effectiveSortBy })
  }

  /**
   * Re-sorts the pane's rows in place. `commit` moves whatever remembers the sort, once the rows are
   * in it; `null` is a re-sort the user didn't pick, which nothing remembers.
   */
  async function sortPane(
    pane: 'left' | 'right',
    { sortBy: column, sortOrder: order }: PaneSort,
    commit: (() => void) | null,
  ) {
    const ref = deps.getPaneRef(pane)
    const listingId = ref?.getListingId()
    if (!ref || !listingId) return
    const previousSort = deps.getPaneSort(pane)
    const previous = previousSort.sortBy
    // The tag sort is the only one the backend can make wait (until every row's tags are read). A re-sort
    // still waiting is replaced by this one: it goes out ahead of the queue, because the backend ends the
    // held call only when the newer one arrives, and that call then ends quietly (`superseded`).
    const hold = ref.getSortHold()
    const replacesHold = hold.active
    hold.release()
    // A re-sort the user didn't start (a settings flip) is of a column the pane already shows settled,
    // so only a picked column holds. Escape sorts back by what the pane showed before the pick.
    const holdToken =
      commit !== null && column === 'tags'
        ? hold.begin(listingId, () => {
            void sortPane(pane, previousSort, null)
          })
        : null
    try {
      await ref.getRowState().changeView({
        jumpQueue: replacesHold,
        isCurrent: () => deps.getPaneRef(pane) === ref,
        request: (token) => {
          const state = collectSortState(ref)
          return resortListing(
            token.listingId,
            column,
            order,
            state.cursorFilename,
            token.includeHidden,
            state.backendSelection,
            getDirectorySortMode(),
            token.sequence,
          )
        },
        install: (result) => {
          // The REQUESTED column persists; the result's effective one only orders the rows.
          commit?.()
          const effects = ref.applyRowResult(result)
          if (commit !== null) sayWhyFallback(pane, { previous, requested: column, effective: result.effectiveSortBy })
          return effects
        },
      })
    } finally {
      if (holdToken !== null) hold.end(holdToken)
    }
  }

  /** Sorts the pane by a sort the user picked, which its folder or its tab then remembers. */
  async function sortPaneByPick(pane: 'left' | 'right', sort: PaneSort): Promise<void> {
    await sortPane(pane, sort, () => {
      deps.setPaneSort(pane, sort.sortBy, sort.sortOrder)
    })
    // Without a pin each tab keeps its own sort, so two panes on one folder can differ.
    if (folderSortPin(deps.getPaneLocation(pane)) !== null) await followFolderSort(pane)
  }

  /** The folder `pane` shows changed its own sort: the other pane follows if it shows that folder too. */
  async function followFolderSort(pane: 'left' | 'right'): Promise<void> {
    const other = pane === 'left' ? 'right' : 'left'
    if (isSameFolder(deps.getPaneLocation(pane), deps.getPaneLocation(other))) await resortPaneWithCurrentSort(other)
  }

  /**
   * The snapshot id a pane is showing, or `null` for an ordinary pane.
   *
   * A search-results pane sorts its SNAPSHOT, in the store, because every consumer
   * resolves the index the user sees against `snapshot.entries[i]`. Its tab's
   * `sortBy` / `sortOrder` belong to the folder the user came from and must not be
   * touched, so this branch returns before any `setPaneSort` or `resortListing`.
   * Reads the pane's own path rather than a capability, because the id is in it.
   */
  function snapshotPaneId(pane: 'left' | 'right'): string | null {
    const currentPath = deps.getPaneRef(pane)?.getCurrentPath()
    return currentPath === undefined ? null : snapshotIdFromPanePath(currentPath)
  }

  /**
   * Whether `column` is Size on a commit list too long to count in full
   * (`git/commit-count-fill.ts`), in which case it says so and the sort stays as it
   * was: most rows there have no count to sort by.
   */
  function refusesSizeSort(pane: 'left' | 'right', column: SortColumn): boolean {
    if (column !== 'size') return false
    const listingId = deps.getPaneRef(pane)?.getListingId()
    const limit = listingId ? commitSizeSortLimit(listingId) : null
    if (limit === null) return false
    addToastForPane(pane, tString('fileExplorer.git.sizeSortTooManyCommits', { limitText: formatInteger(limit) }), {
      level: 'info',
    })
    return true
  }

  async function handleSortChange(pane: 'left' | 'right', newColumn: SortColumn): Promise<void> {
    // Cancel any active rename on the affected pane (sort invalidates indices)
    deps.getPaneRef(pane)?.cancelRename()
    // Re-sort changes the listing's index space; any in-flight type-to-jump
    // match would land on the wrong row.
    deps.getPaneRef(pane)?.clearJumpState()

    const snapshotId = snapshotPaneId(pane)
    if (snapshotId !== null) {
      // The same tri-state a header click runs, so the keyboard and the mouse
      // can't disagree about where the third press lands.
      await sortSnapshotPane(pane, snapshotId, nextSnapshotSort(getSnapshot(snapshotId)?.sort ?? null, newColumn))
      return
    }

    const paneRef = deps.getPaneRef(pane)
    const listingId = paneRef?.getListingId()
    if (!listingId) return
    if (refusesSizeSort(pane, newColumn)) return

    const { sortBy, sortOrder } = deps.getPaneSort(pane)
    const newOrder = newColumn === sortBy ? getNewSortOrder(newColumn, sortBy, sortOrder) : defaultSortOrders[newColumn]

    await sortPaneByPick(pane, { sortBy: newColumn, sortOrder: newOrder })
  }

  async function resortPaneWithCurrentSort(pane: 'left' | 'right'): Promise<void> {
    const snapshotId = snapshotPaneId(pane)
    if (snapshotId !== null) {
      // `directorySortMode` crosses to the backend comparator on every snapshot
      // sort too, so a snapshot pane already ordered by a column has to re-ask
      // when the setting flips. One in the ranked order has nothing to redo.
      const sort = getSnapshot(snapshotId)?.sort
      if (sort) await sortSnapshot(snapshotId, sort)
      return
    }

    const paneRef = deps.getPaneRef(pane)
    const listingId = paneRef?.getListingId()
    if (!listingId) return

    await sortPane(pane, deps.getPaneSort(pane), null)
  }

  async function setSort(column: SortColumn, order: 'asc' | 'desc', pane: 'left' | 'right'): Promise<void> {
    const newOrderAsked: SortOrder = order === 'asc' ? 'ascending' : 'descending'
    const snapshotId = snapshotPaneId(pane)
    if (snapshotId !== null) {
      // The atomic set names both halves, so there is no cycle to run and no way
      // to ask for the ranked order through it. An agent restores that by opening
      // the snapshot again.
      await sortSnapshotPane(pane, snapshotId, { column, order: newOrderAsked })
      return
    }

    const paneRef = deps.getPaneRef(pane)
    const listingId = paneRef?.getListingId()
    if (!listingId) return
    if (refusesSizeSort(pane, column)) return

    await sortPaneByPick(pane, { sortBy: column, sortOrder: newOrderAsked })
  }

  function setSortColumn(column: SortColumn, pane?: 'left' | 'right'): void {
    void handleSortChange(pane ?? deps.getFocusedPane(), column)
  }

  function setSortOrder(order: 'asc' | 'desc' | 'toggle', pane?: 'left' | 'right'): void {
    const targetPane = pane ?? deps.getFocusedPane()
    // On a snapshot pane the live order is the SNAPSHOT's, and a pane in the
    // ranked order has no column to re-point, so there is nothing to flip.
    const snapshotId = snapshotPaneId(targetPane)
    const snapshotSort = snapshotId === null ? null : (getSnapshot(snapshotId)?.sort ?? null)
    if (snapshotId !== null && snapshotSort === null) return
    const { sortOrder: currentOrder, sortBy: currentColumn } = snapshotSort
      ? { sortOrder: snapshotSort.order, sortBy: snapshotSort.column }
      : deps.getPaneSort(targetPane)

    let newOrder: SortOrder
    if (order === 'toggle') {
      newOrder = currentOrder === 'ascending' ? 'descending' : 'ascending'
    } else {
      newOrder = order === 'asc' ? 'ascending' : 'descending'
    }

    if (newOrder === currentOrder) return
    // A snapshot pane takes the order straight: routing it through the cycle
    // would land the third press on the ranked order instead of the flip asked
    // for. An ordinary pane re-applies by pretending to click the same column,
    // which is what triggers the toggle in the handler.
    if (snapshotId !== null) void sortSnapshot(snapshotId, { column: currentColumn, order: newOrder })
    else void handleSortChange(targetPane, currentColumn)
  }

  /** The column `pane` ASKED for: a snapshot pane's own (`null` in its ranked order), else the tab's. */
  function requestedColumn(pane: 'left' | 'right'): SortColumn | null {
    const snapshotId = snapshotPaneId(pane)
    if (snapshotId !== null) return getSnapshot(snapshotId)?.sort?.column ?? null
    return deps.getPaneSort(pane).sortBy
  }

  /**
   * What the header popup offers for the folder's own sort, by the column whose header was clicked: the
   * way back on the column the folder is already pinned to, else a pin by the clicked column, in the
   * direction it's sorted in now or its default one. `null` where there's no folder to pin.
   */
  function folderSortOffer(pane: 'left' | 'right', clicked: SortColumn | null): FolderSortPick | null {
    const folder = deps.getPaneLocation(pane)
    if (!canPinFolderSort(folder)) return null
    const shown = deps.getPaneSort(pane)
    const column = clicked ?? shown.sortBy
    if (folderSortPin(folder)?.sortBy === column) return { kind: 'unpin' }
    return { kind: 'pin', column, order: column === shown.sortBy ? shown.sortOrder : defaultSortOrders[column] }
  }

  async function openHeaderSortMenu(pane: 'left' | 'right', { anchor, column }: SortMenuRequest): Promise<void> {
    await showHeaderSortMenu({
      pane,
      requested: requestedColumn(pane),
      folderSort: folderSortOffer(pane, column),
      columns: deps.getHeaderColumns?.(pane) ?? null,
      anchor,
    })
  }

  async function applyFolderSortPick(pane: 'left' | 'right', pick: FolderSortPick): Promise<void> {
    const folder = deps.getPaneLocation(pane)
    // The menu was built for a pane that may have moved on since.
    if (!canPinFolderSort(folder)) return
    const ref = deps.getPaneRef(pane)
    const loading = ref?.getRowState().unsettledBy().includes('loading') ?? false
    // On its way into another folder, the pane's location is still the one it's leaving: no pick there.
    if (ref && loading && !isSameFolder(folder, { ...folder, path: ref.getCurrentPath() })) return
    const next = pick.kind === 'pin' ? { sortBy: pick.column, sortOrder: pick.order } : deps.getTabSort(pane)
    const commit = () => {
      if (pick.kind === 'pin') pinFolderSort(folder, next)
      else unpinFolderSort(folder)
    }

    const shown = deps.getPaneSort(pane)
    // The rows are in that order already, or there are none: a folder that didn't open, or one still
    // loading, whose rows land in the sort it has by then (`listing-loader.ts`'s `onSortOutdated`).
    const inOrder = shown.sortBy === next.sortBy && shown.sortOrder === next.sortOrder
    if (inOrder || loading || !ref?.getListingId()) {
      commit()
      await followFolderSort(pane)
      return
    }
    if (pick.kind === 'pin' && refusesSizeSort(pane, next.sortBy)) return
    // Re-ordering the rows invalidates their indices, as a header click does.
    ref.cancelRename()
    ref.clearJumpState()
    await sortPane(pane, next, commit)
    await followFolderSort(pane)
  }

  async function toggleFolderSortPin(): Promise<void> {
    const pane = deps.getFocusedPane()
    const folder = deps.getPaneLocation(pane)
    if (!canPinFolderSort(folder)) {
      addToastForPane(pane, tString('fileExplorer.folderSort.noFolder'), { level: 'info' })
      return
    }
    const { sortBy, sortOrder } = deps.getPaneSort(pane)
    await applyFolderSortPick(
      pane,
      folderSortPin(folder) === null ? { kind: 'pin', column: sortBy, order: sortOrder } : { kind: 'unpin' },
    )
  }

  async function pickSortColumn(pane: 'left' | 'right', column: SortColumn): Promise<void> {
    // The checked item: a click would flip the order, which a menu that shows no order can't promise.
    if (requestedColumn(pane) === column) return
    await handleSortChange(pane, column)
  }

  return {
    handleSortChange,
    resortPaneWithCurrentSort,
    setSort,
    setSortColumn,
    setSortOrder,
    openHeaderSortMenu,
    pickSortColumn,
    applyFolderSortPick,
    toggleFolderSortPin,
  }
}
