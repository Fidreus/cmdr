// Search IPC commands: typed wrappers for the backend search engine.

import { type UnlistenFn } from '@tauri-apps/api/event'
import { commands, events } from '#lib/ipc/bindings.js'
import type { PrepareResult } from './ipc-types'
import { forwardIpc, listenEvent, throwIpcError, unwrapIpc, unwrapVoidIpc } from './ipc-types'
import type { HistoryEntry, TranslateResult } from '#lib/ipc/bindings.js'

/**
 * Starts loading a volume's search index in the background.
 * Returns immediately with current readiness state.
 * Emits "search-index-ready" when load completes.
 *
 * `volumeId` defaults to the boot volume. Call it again when the dialog's target
 * volume changes, so that volume warms while the user is still typing.
 */
export async function prepareSearchIndex(volumeId: string | null = null): Promise<PrepareResult> {
  const res = await commands.prepareSearchIndex(volumeId)
  if (res.status === 'error') throwIpcError(res.error)
  return res.data
}

/** Searches the in-memory index. Returns empty results if index isn't loaded yet. */
export const searchFiles = unwrapIpc(() => commands.searchFiles)

/**
 * Orders a search-results pane's rows, answering with the input indices in the
 * order they should render and the column that order follows (Modified for a
 * date the index doesn't store).
 *
 * The one place a snapshot pane's order is decided, and it runs the SAME
 * comparator every directory listing sorts by, so the two can't drift. Callers go
 * through `#lib/search/snapshot-sort.svelte.ts` rather than here directly.
 */
export const sortSearchResults = forwardIpc(() => commands.sortSearchResults)

/**
 * Starts a search that answers over TIME: the index's half first, then whatever the
 * index can't answer for, walked live.
 *
 * Resolves as soon as routing has picked its one volume; everything else arrives as
 * `search-progress` / `search-complete` / `search-cancelled` / `search-error`, each
 * stamped with `runId`. The CALLER mints the id (as it does a listing id), so no event
 * can arrive against one the frontend hasn't seen. Starting a run supersedes every
 * dialog run with a smaller `order` (its events stop, its walk carries on), and a run
 * that arrives after a larger one starts out superseded, so the question asked last wins
 * whatever order the starts reach the backend in.
 */
export const searchFilesStreaming = unwrapIpc(() => commands.searchFilesStreaming)

/** Stops a live search and the walk behind it. Resolves to whether there was one. */
export const cancelSearch = unwrapIpc(() => commands.cancelSearch)

/**
 * Whether a live search will still report its ending (registered, not superseded, not
 * ended). Read AFTER installing the listeners that wait for that ending: a `true` then
 * means the terminal event can't slip past them.
 */
export const isSearchRunLive = forwardIpc(() => commands.isSearchRunLive)

/** A live search's batches, and where the run has got to. */
export const onSearchProgress = listenEvent(() => events.searchProgress)

/** A live search finished on its own terms. ❌ Not the same as "the answer is complete". */
export const onSearchComplete = listenEvent(() => events.searchComplete)

/** Somebody stopped a live search. Its results stay on screen; they're all real. */
export const onSearchCancelled = listenEvent(() => events.searchCancelled)

/** A live search couldn't run at all. Typed reason plus the sentence to show. */
export const onSearchError = listenEvent(() => events.searchError)

/**
 * Signals that the search dialog closed. Starts the idle timer for index eviction
 * and stops every live search but `keepRunId`.
 *
 * A walk outlives the dialog only through "Open in pane", where its results are on
 * screen in a pane and still growing — that is the one run to name here. Everything
 * else is a query nobody is reading any more.
 */
export async function releaseSearchIndex(keepRunId: string | null = null): Promise<void> {
  const res = await commands.releaseSearchIndex(keepRunId)
  if (res.status === 'error') throwIpcError(res.error)
}

/**
 * Translates a natural language query into structured search filters using the configured LLM.
 *
 * `currentType` is the dialog's `Files | Folders | Both` toggle as context (`true` = folders,
 * `false` = files, `null` = both). The AI may set the type or leave it; when it returns nothing,
 * the caller keeps the user's choice (see `applyTypeFromAi`).
 */
export async function translateSearchQuery(
  naturalQuery: string,
  currentType: boolean | null = null,
): Promise<TranslateResult> {
  const res = await commands.translateSearchQuery(naturalQuery, currentType)
  if (res.status === 'error') throwIpcError(res.error)
  return res.data
}

/** Parses a scope string into structured include/exclude data. */
export const parseSearchScope = forwardIpc(() => commands.parseSearchScope)

/** Returns the list of system/build/cache directory names excluded by default. */
export const getSystemDirExcludes = forwardIpc(() => commands.getSystemDirExcludes)

/**
 * Listens for a volume's search arena landing (emitted after a background load completes).
 * The event NAMES its volume: a search covers one volume, so readiness is only ever true of
 * a particular one.
 */
export function onSearchIndexReady(handler: (volumeId: string, entryCount: number) => void): Promise<UnlistenFn> {
  return events.searchIndexReady.listen((event) => {
    handler(event.payload.volumeId, event.payload.entryCount)
  })
}

/** Returns the persisted recent-searches entries (newest first). `limit = null` returns all. */
export async function getRecentSearches(limit: number | null = null): Promise<HistoryEntry[]> {
  return commands.getRecentSearches(limit)
}

/** Adds an entry to the recent-searches store. The backend dedupes by canonical key and caps. */
export async function addRecentSearch(entry: HistoryEntry, maxCount: number | null = null): Promise<void> {
  const res = await commands.addRecentSearch(entry, maxCount)
  if (res.status === 'error') throwIpcError(res.error)
}

/** Removes a single recent-search entry by id. No-op if the id isn't present. */
export const removeRecentSearch = unwrapVoidIpc(() => commands.removeRecentSearch)

/** Clears every recent-search entry. */
export const clearRecentSearches = unwrapVoidIpc(() => commands.clearRecentSearches)

/** Live-applies a new `search.recentSearches.maxCount` cap. */
export const applyRecentSearchesMaxCount = unwrapVoidIpc(() => commands.applyRecentSearchesMaxCount)
