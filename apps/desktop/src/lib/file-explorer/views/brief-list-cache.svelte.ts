/**
 * The prefetch buffer behind `BriefList.svelte`: which entries the view currently
 * holds, and every rule for keeping them in step with the backend listing.
 *
 * Full's twin is `full-list-cache.svelte.ts`. They stay two files because the in-flight
 * flag differs: here it's `$state`, so the view's refresh effect re-runs when a fetch
 * lands and catches up on whatever was scrolled into meanwhile, and a queued forced fetch
 * reads the window again rather than replaying the one it was asked for. Brief also has no
 * static entries and shows no date, so Full's rules for those have no place here.
 *
 * ❌ Each dep is its own GETTER, not one bag read whole: every method subscribes the
 * caller's `$effect` to exactly the props it reads (`DETAILS.md` § "Gotchas").
 */

import type { FileEntry } from '../types'
import { getDirStatsBatch, type ListingIndexSizesChanged } from '#lib/tauri-commands/index.js'
import { noteRenderedFolderSizes } from '#lib/indexing/first-size-timing.js'
import { dependOn } from '#lib/utils/reactivity.js'
import {
  createParentEntry,
  createRowKeys,
  getEntryAt as getEntryAtUtil,
  indexOfEntry as indexOfEntryUtil,
  fetchVisibleRange as fetchVisibleRangeUtil,
  calculateFetchRange,
  isRangeCached,
  shouldResetCache,
  refetchIconsForEntries,
  updateIndexSizesInPlace,
  applyFolderSizes,
  type DirStats,
} from './file-list-utils'
import { trailingRowWithin } from './trailing-row'

/** Live reads of `BriefList`'s props and layout. One getter each; see the ❌ note above. */
export interface BriefListCacheDeps {
  listingId: () => string
  /** The volume this listing is on, for the first-honest-size measurement. */
  volumeId: () => string
  totalCount: () => number
  includeHidden: () => boolean
  hasParent: () => boolean
  parentPath: () => string
  currentPath: () => string
  cacheGeneration: () => number
  softRefreshTick: () => number
  /** The columns the virtual window covers, `endIndex` exclusive. */
  columnWindow: () => { startIndex: number; endIndex: number }
  itemsPerColumn: () => number
  /** Where the trailing action row sits, or `null` without one (`trailing-row.ts`). */
  trailingIndex: () => number | null
  onSyncStatusRequest: () => ((paths: string[]) => void) | undefined
  onIndexStatusRequest: () => ((paths: string[]) => void) | undefined
  onFolderCoverageRequest: () => ((folderPaths: string[]) => void) | undefined
  /** The pane wants its rows' Finder tags (`paneWantsTags`): visible rows then read theirs first. */
  wantsTags: () => boolean
}

/** One column ready to render. */
export interface BriefColumn {
  columnIndex: number
  /** `key` is unique in the column, unlike the path (`createRowKeys`). */
  files: { key: string; file: FileEntry; globalIndex: number }[]
  /** The trailing row's index when this column draws it, else `null`. */
  trailingAt: number | null
}

/** What `syncToProps` decided this pass; `'idle'` means "don't fetch either" (no listing, or nothing measured yet). */
export type BriefCacheSync = 'reset' | 'refresh' | 'none' | 'idle'

export interface BriefListCache {
  /** The entry at a UI index, or `undefined` when it isn't in the window. */
  getEntryAt: (globalIndex: number) => FileEntry | undefined
  /** The UI index of a loaded row, or `undefined` when it isn't in the window. */
  indexOfEntry: (path: string, cursorIndex: number) => number | undefined
  /** The window's columns with the rows held for them, skipping indices not yet fetched. Reactive. */
  windowColumns: () => BriefColumn[]
  /**
   * Fetches the entries of the visible columns. `force` skips the "already cached"
   * short-circuit: for a changed backing listing (a file watcher diff), where the cached
   * entries are stale even though the range indices may still match.
   */
  fetch: (force?: boolean) => Promise<void>
  /** Re-runs the reset / soft-refresh decision against the current props. `ready: false` only subscribes. */
  syncToProps: (ready: boolean) => BriefCacheSync
  /** Refreshes index size fields on cached directories AND on the `..` row. */
  refreshIndexSizes: () => void
  /** Applies a pushed index-size change to the cached rows and the `..` row (no IPC, bar a `full` change). */
  applyIndexSizes: (change: ListingIndexSizesChanged) => void
  /** Re-fetches icons for the cached entries (icon cache cleared). */
  refetchIcons: () => void
  /** Loads (or clears) the current folder's recursive stats for the `..` row. */
  syncParentDirStats: () => void
}

export function createBriefListCache(deps: BriefListCacheDeps): BriefListCache {
  let entries = $state<FileEntry[]>([])
  let range = $state({ start: 0, end: 0 })
  // Recursive stats for the CURRENT directory (shown on the ".." row so that space isn't wasted).
  let parentDirStats = $state<DirStats | null>(null)
  // ❌ Not a plain local: the view's refresh effect subscribes to it (see the header).
  let isFetching = $state(false)
  let forceFetchAfterCurrent = false
  let fetchEpoch = 0
  // The epoch `entries` was fetched in. After a cold context change the old rows stay
  // painted until the forced fetch lands, but they no longer match the indices, so
  // lookups must not hand them out as the entry under the cursor.
  let entriesEpoch = 0
  // The listing and `..` row `entries` were fetched under. Rows retained from another
  // listing paint under their own `..`: the new one can be one of the old rows (`/a` →
  // `/a/b/c` makes it `/a/b`), a duplicate key in the keyed `#each`.
  let entriesListingId = ''
  let entriesParentRow = { hasParent: false, parentPath: '' }

  // Previous prop values, so `syncToProps` can tell a cold context change from a
  // diff-driven one. Plain locals: they're bookkeeping, nothing renders them.
  let prevCacheProps = { listingId: '', includeHidden: false, cacheGeneration: 0 }
  let prevSoftTick = 0
  let prevTotalCount = 0

  /** The cached rows that are safe to act on: none while retained rows await replacement. */
  function actionableEntries(): FileEntry[] {
    return entriesEpoch === fetchEpoch ? entries : []
  }

  async function fetch(force = false): Promise<void> {
    const listingId = deps.listingId()
    if (!listingId) return
    if (isFetching) {
      if (force) forceFetchAfterCurrent = true
      return
    }
    const capturedEpoch = fetchEpoch
    const hasParent = deps.hasParent()
    const parentPath = deps.parentPath()
    const totalCount = deps.totalCount()

    // Calculate which backend indices we need (convert column range to item range)
    const { startIndex, endIndex } = deps.columnWindow()
    const itemsPerColumn = deps.itemsPerColumn()
    const startItem = startIndex * itemsPerColumn
    const endItem = Math.min(endIndex * itemsPerColumn, totalCount)

    // Check if range is already cached BEFORE setting isFetching
    // This prevents blocking subsequent fetches when data is already available
    const { fetchStart, fetchEnd } = calculateFetchRange({ startItem, endItem, hasParent, totalCount })
    if (!force && isRangeCached(fetchStart, fetchEnd, range)) {
      return // Already cached
    }

    isFetching = true
    try {
      const result = await fetchVisibleRangeUtil({
        listingId,
        startItem,
        endItem,
        hasParent,
        totalCount,
        includeHidden: deps.includeHidden(),
        cachedRange: range,
        onSyncStatusRequest: deps.onSyncStatusRequest(),
        onIndexStatusRequest: deps.onIndexStatusRequest(),
        onFolderCoverageRequest: deps.onFolderCoverageRequest(),
        wantsTags: deps.wantsTags(),
        force,
      })
      if (result && capturedEpoch === fetchEpoch && listingId === deps.listingId()) {
        entries = result.entries
        range = result.range
        entriesEpoch = capturedEpoch
        entriesListingId = listingId
        entriesParentRow = { hasParent, parentPath }
        noteRenderedFolderSizes(entries, deps.volumeId())
      }
    } catch {
      // Never leave rows from another listing under the current breadcrumb.
      if (force && capturedEpoch === fetchEpoch && listingId === deps.listingId()) {
        entries = []
        range = { start: 0, end: 0 }
        entriesEpoch = capturedEpoch
      }
    } finally {
      isFetching = false
      if (forceFetchAfterCurrent) {
        forceFetchAfterCurrent = false
        void fetch(true)
      }
    }
  }

  function windowColumns(): BriefColumn[] {
    // MUST read reactive state to establish dependency tracking
    // Create local copies so the caller's `$derived` re-runs when these change
    const held = [...entries] // Spread to read all elements
    const rangeStart = range.start
    const rangeEnd = range.end
    const live = { hasParent: deps.hasParent(), parentPath: deps.parentPath() }
    const retained = held.length > 0 && entriesListingId !== deps.listingId()
    const parentRow = retained ? entriesParentRow : live
    const { startIndex, endIndex } = deps.columnWindow()
    const itemsPerColumn = deps.itemsPerColumn()
    const totalCount = deps.totalCount()
    const trailingIndex = deps.trailingIndex()

    const columns: BriefColumn[] = []
    for (let col = startIndex; col < endIndex; col++) {
      const startFileIndex = col * itemsPerColumn
      const endFileIndex = Math.min(startFileIndex + itemsPerColumn, totalCount)
      const files: BriefColumn['files'] = []
      const keyOf = createRowKeys()
      for (let i = startFileIndex; i < endFileIndex; i++) {
        // Inline getEntryAt logic to use local variables
        let entry: FileEntry | undefined
        if (parentRow.hasParent && i === 0) {
          entry = createParentEntry(parentRow.parentPath, parentDirStats ?? undefined)
        } else {
          const backendIndex = parentRow.hasParent ? i - 1 : i
          if (backendIndex >= rangeStart && backendIndex < rangeEnd) {
            entry = held[backendIndex - rangeStart]
          }
        }
        if (entry) {
          files.push({ key: keyOf(entry.path), file: entry, globalIndex: i })
        }
      }
      const trailingAt = trailingRowWithin(trailingIndex, startFileIndex, startFileIndex + itemsPerColumn)
      if (files.length > 0 || trailingAt !== null) {
        columns.push({ columnIndex: col, files, trailingAt })
      }
    }
    return columns
  }

  function syncToProps(ready: boolean): BriefCacheSync {
    const currentProps = {
      listingId: deps.listingId(),
      includeHidden: deps.includeHidden(),
      cacheGeneration: deps.cacheGeneration(),
    }
    const currentTotal = deps.totalCount()
    const currentTick = deps.softRefreshTick()
    if (!currentProps.listingId || !ready) return 'idle'

    if (shouldResetCache(currentProps, prevCacheProps)) {
      fetchEpoch++
      prevCacheProps = currentProps
      prevTotalCount = currentTotal
      prevSoftTick = currentTick
      return 'reset'
    }

    if (currentTotal !== prevTotalCount || currentTick !== prevSoftTick) {
      prevTotalCount = currentTotal
      prevSoftTick = currentTick
      return 'refresh'
    }

    return 'none'
  }

  function refreshIndexSizes(): void {
    const hasParent = deps.hasParent()
    if (entries.length === 0 && !hasParent) return
    void updateIndexSizesInPlace(entries, hasParent ? deps.currentPath() : undefined).then((stats) => {
      parentDirStats = stats
      noteRenderedFolderSizes(entries, deps.volumeId())
    })
  }

  function applyIndexSizes(change: ListingIndexSizesChanged): void {
    if (change.full) {
      refreshIndexSizes()
      return
    }
    applyFolderSizes(entries, change.folders)
    if (change.currentDirChanged && deps.hasParent()) parentDirStats = change.currentDir
    noteRenderedFolderSizes(entries, deps.volumeId())
  }

  function syncParentDirStats(): void {
    const currentPath = deps.currentPath()
    if (!deps.hasParent() || !currentPath) {
      parentDirStats = null
      return
    }
    dependOn(deps.cacheGeneration())
    void getDirStatsBatch([currentPath])
      .then((results) => {
        parentDirStats = results[0] ?? null
      })
      .catch(() => {
        // Silently ignore -- indexing may not be initialized yet.
      })
  }

  return {
    getEntryAt: (globalIndex) =>
      getEntryAtUtil(
        globalIndex,
        deps.hasParent(),
        deps.parentPath(),
        actionableEntries(),
        range,
        parentDirStats ?? undefined,
      ),
    indexOfEntry: (path, cursorIndex) =>
      indexOfEntryUtil(path, deps.hasParent(), actionableEntries(), range, cursorIndex),
    windowColumns,
    fetch,
    syncToProps,
    refreshIndexSizes,
    applyIndexSizes,
    refetchIcons: () => {
      if (entries.length > 0) refetchIconsForEntries(entries)
    },
    syncParentDirStats,
  }
}
