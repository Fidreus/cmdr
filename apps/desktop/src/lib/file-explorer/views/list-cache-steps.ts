/**
 * The two steps Brief's and Full's caches take alike: telling a new listing from a changed one,
 * and reading a window of rows. What each view does around them is its own cache's
 * (`brief-list-cache.svelte.ts`, `full-list-cache.svelte.ts`).
 *
 * ❌ Each dep is its own GETTER, as in the caches: a call subscribes the caller's `$effect` to
 * exactly the props it reads.
 */

import { fetchVisibleRange, shouldResetCache } from './file-list-utils'

/**
 * What a sync decided this pass. `'idle'` means "nothing to do, and don't fetch either" (no
 * listing, no measured container yet, or a static-entries pane).
 */
export type CacheSync = 'reset' | 'refresh' | 'none' | 'idle'

interface CacheSyncDeps {
  listingId: () => string
  includeHidden: () => boolean
  cacheGeneration: () => number
  totalCount: () => number
  softRefreshTick: () => number
}

/** Remembers the props of the last pass, so each call can tell a cold context change from a diff-driven one. */
export function createCacheSync(deps: CacheSyncDeps): (ready: boolean) => CacheSync {
  // Plain locals: they're bookkeeping, nothing renders them.
  let prevCacheProps = { listingId: '', includeHidden: false, cacheGeneration: 0 }
  let prevTotalCount = 0
  let prevSoftTick = 0

  return (ready) => {
    const currentProps = {
      listingId: deps.listingId(),
      includeHidden: deps.includeHidden(),
      cacheGeneration: deps.cacheGeneration(),
    }
    const currentTotal = deps.totalCount()
    const currentTick = deps.softRefreshTick()
    if (!currentProps.listingId || !ready) return 'idle'

    const reset = shouldResetCache(currentProps, prevCacheProps)
    const moved = currentTotal !== prevTotalCount || currentTick !== prevSoftTick
    if (!reset && !moved) return 'none'

    if (reset) prevCacheProps = currentProps
    prevTotalCount = currentTotal
    prevSoftTick = currentTick
    return reset ? 'reset' : 'refresh'
  }
}

interface RowReadDeps {
  includeHidden: () => boolean
  onSyncStatusRequest: () => ((paths: string[]) => void) | undefined
  onIndexStatusRequest: () => ((paths: string[]) => void) | undefined
  onFolderCoverageRequest: () => ((folderPaths: string[]) => void) | undefined
  wantsTags: () => boolean
}

type RowWindow = Pick<
  Parameters<typeof fetchVisibleRange>[0],
  'listingId' | 'startItem' | 'endItem' | 'hasParent' | 'totalCount' | 'cachedRange' | 'force'
>

/** Reads a window of rows, with what the pane wants to know about them. */
export function readRowWindow(deps: RowReadDeps, rows: RowWindow): ReturnType<typeof fetchVisibleRange> {
  return fetchVisibleRange({
    ...rows,
    includeHidden: deps.includeHidden(),
    onSyncStatusRequest: deps.onSyncStatusRequest(),
    onIndexStatusRequest: deps.onIndexStatusRequest(),
    onFolderCoverageRequest: deps.onFolderCoverageRequest(),
    wantsTags: deps.wantsTags(),
  })
}
