/**
 * What the listing loader (`listing-loader.ts`) and its pane agree on: the pane state and
 * collaborators it reads and writes through injected accessors, and what it offers back.
 */
import type { ConnectionState, SortColumn } from '../../types'
import type { CloudDownload, ListingError, ListingPhase, StalledOn } from '#lib/ipc/bindings.js'
import type { HistoryCursor } from '../../navigation/navigation-history'
import type { ListingDirectorySortMode } from '#lib/settings/index.js'
import type { CanonicalPath } from '#lib/path/canonical.js'
import type { BrowseUnlockRequest } from '../dialogs/dialog-props'
import type { PaneSort } from '../sorting/folder-sort-pins.svelte'
import type { ListingTop } from '../navigate/top-folder-parent-pane.svelte'
import type { CancelLoadingPayload, ListViewAPI, LoadDirectoryArgs, SwapState, VolumeChangePayload } from '../types'
import type { VolumeCapabilities } from '../volume/volume-capabilities'

/**
 * What a stalled listing waits on (`listing-stalled`): the mount under its folder, and, for a
 * listing inside an archive whose file is only in the cloud, that download, which the screen
 * says instead (getcmdr/cmdr#1934).
 */
export interface PaneStall {
  stalledOn: StalledOn
  cloudDownload: CloudDownload | null
}

export interface ListingLoaderDeps {
  paneId: 'left' | 'right'

  // Reactive reads (props + deriveds).
  getVolumeId: () => string
  getVolumePath: () => string
  /** The pane volume's session state: the deleted-path walk-up waits longer on a live one (`probeTimeoutMs`). */
  getConnectionState: () => ConnectionState | null | undefined
  getCurrentPath: () => string
  setCurrentPath: (path: string) => void
  getCanonicalPath: () => CanonicalPath | null
  getIncludeHidden: () => boolean
  /**
   * The sort the folder at `path` opens in: its own where it has one, else the tab's. ❗ Asked for the
   * TARGET, never the pane's current folder: the pane moves only once the listing lands.
   */
  getSortFor: (path: string) => PaneSort
  /** A listing landed in another order than its folder now shows (`getSortFor`): sort it in place. */
  onSortOutdated?: () => void
  getDirectorySortMode: () => ListingDirectorySortMode
  getCaps: () => VolumeCapabilities
  getHasParent: () => boolean
  getIsMtpView: () => boolean
  getViewMode: () => string
  /** The pane wants the Finder tags of a listing sorted by `sortBy` read (`paneWantsTags`), so the backend sweeps them. */
  getWantsTags: (sortBy: SortColumn) => boolean
  getBriefListRef: () => ListViewAPI | undefined
  getFullListRef: () => ListViewAPI | undefined

  // Pane lifecycle `$state` — stays in FilePane, read/written through here.
  getListingId: () => string
  setListingId: (id: string) => void
  getLoading: () => boolean
  setLoading: (loading: boolean) => void
  getTotalCount: () => number
  setTotalCount: (count: number) => void
  /**
   * The hidden items an empty pane hides (`hiddenCount` on `listing-complete`), for its
   * empty state. Zero whenever the pane shows rows or hidden files.
   */
  getHiddenCount: () => number
  setHiddenCount: (count: number) => void
  /** The files the listing's archive holds and can't show (`unlistedCount` on `listing-complete`), zero outside one. */
  getUnlistedCount: () => number
  setUnlistedCount: (count: number) => void
  /**
   * The column the shown rows are ordered by (`null` before any listing landed).
   * Written only together with the rows it describes: a landed listing, a swap.
   */
  getEffectiveSortBy: () => SortColumn | null
  setEffectiveSortBy: (column: SortColumn | null) => void
  getLastSequence: () => number
  setLastSequence: (sequence: number) => void
  setError: (error: string | null) => void
  /** The typed error the pane shows, ❌ never its words: the pane renders them, so they follow a language switch. */
  setListingError: (error: ListingError | null) => void
  setOpeningFolder: (opening: boolean) => void
  /** What the folder waits on once its volume stopped answering mid-read (`listing-stalled`), or `null`;
   *  cleared by anything else heard for the load. */
  setStalled: (stall: PaneStall | null) => void
  setLoadingCount: (count: number | undefined) => void
  /** The work the listing does before its first entry (a backup's index load), or `null` while it only enumerates. */
  setLoadingPhase: (phase: ListingPhase | null) => void
  setFinalizingCount: (count: number | undefined) => void
  setVolumeRootFromEvent: (root: string | undefined) => void
  /**
   * What a listing (or a failed one) said about its folder's way up: whether it's the volume's
   * top, and where `..` leads out of it (`top-folder-parent-pane.svelte.ts`).
   */
  noteListingTop: (top: ListingTop) => void

  // Shared FilePane state the loader pokes (RAW setters — NOT the FilePaneAPI
  // `setCursorIndex`, which scrolls / ticks / syncs MCP; the loader does its own).
  getCursorIndex: () => number
  /** The name of the entry under the cursor, so a re-list of a lost listing keeps the cursor on it. */
  getCursorName: () => string | undefined
  setCursorIndexRaw: (index: number) => void
  /**
   * Takes the pending Back / Forward cursor restore when it's meant for `path`.
   * Clears it either way, so a restore never outlives the next load.
   */
  takeHistoryCursor: (path: string) => HistoryCursor | undefined
  clearEntryUnderCursor: () => void
  clearSyncStatusMap: () => void
  clearIndexStatusMap: () => void
  clearFolderCoverageMap: () => void
  clearSyncRetryTimer: () => void
  bumpCacheGeneration: () => void

  // Collaborators created in FilePane.
  selection: {
    clearSelection: () => void
    getSelectedIndices: () => number[]
    setSelectedIndices: (indices: number[]) => void
  }
  renameCancel: () => void
  /** Drops what a chain reported about the listing being left. */
  renameForgetChainReports: () => void
  jumpClear: () => void
  syncMcp: () => void
  fetchEntryUnderCursor: () => void
  fetchListingStats: () => void

  // Callbacks bubbled to the parent.
  onPathChange?: (path: string) => void
  /**
   * Takes the volume's own spelling of the listed directory as the pane's path,
   * re-spelling the tab and its history in place (`FilePane.adoptStoredPath`).
   */
  adoptStoredPath: (path: string) => void
  onVolumeChange?: (change: VolumeChangePayload) => void
  onMtpFatalError?: (error: string) => void
  onCancelLoading?: (cancelled: CancelLoadingPayload) => void
  /**
   * A locked container (a header-encrypted `-mhe=on` 7z, a restic repo) needs
   * its password even to LIST it. Fired on top of the fallback error pane, so the
   * parent can raise the browse-time password prompt. `retry` re-lists the SAME
   * directory (after the password is in the re-list succeeds); `wrongAttempt`
   * swaps the prompt copy after a rejected password.
   */
  onNeedsPassword?: (info: BrowseUnlockRequest) => void
}

export interface ListingLoader {
  loadDirectory: (args: LoadDirectoryArgs) => Promise<void>
  navigateToParent: () => Promise<boolean>
  navigateToPath: (args: LoadDirectoryArgs) => Promise<void>
  navigateToFallback: (validPath: string | null) => void
  handleCancelLoading: () => void
  whenLoadSettles: () => Promise<void>
  resetLoadingState: (errorMessage?: string, preserveTotalCount?: boolean, listingError?: ListingError | null) => void
  getSwapState: () => SwapState
  adoptListing: (state: SwapState) => void
  /**
   * The pane goes to rows that are no listing (search results): ends the listing or the load it had, and
   * drops the selection, whose row numbers name other files there.
   */
  leaveListing: () => void
  /** Full listing teardown for the owning component's `onDestroy`. */
  cleanup: () => void
}
