/**
 * The Synchronize folders grid's frontend half: the rows the backend answered (by visible index),
 * the cursor, and the selection an action applies to. ❌ No tree model here: the session owns the
 * pairs, their open state, the filters, and which rows show (`crates/cmdr-sync/DETAILS.md` § The
 * view); this pages windows of it (`sync_get_rows`, at most 500 rows) for `ColumnList`.
 *
 * - **One request in flight, generation-tagged.** A new view (filters, an opened folder, a new
 *   comparison) bumps `generation` and drops the held rows; an answer asked at an older one is
 *   ignored, so a slow page can't paint rows of a view that's gone.
 * - **Selection is visible indexes**, anchored like a file list's: ⇧↑ / ⇧↓ and ⇧-click extend
 *   from the anchor, ⌘-click toggles one. A new view clears it (the indexes mean other rows).
 */

import { SvelteMap, SvelteSet } from 'svelte/reactivity'
import type { ColumnListWindowedSource } from '#lib/ui/column-list-types.js'
import { syncGetRows, type SyncError, type SyncRow } from '#lib/tauri-commands/sync.js'
import { getAppLogger } from '#lib/logging/logger.js'

const log = getAppLogger('sync')

/** The backend's cap on one window (`MAX_WINDOW`). */
export const MAX_PAGE = 500
/** Rows asked for above and below the drawn range, so a short scroll lands on loaded rows. */
export const OVERSCAN_ROWS = 50

export interface SyncGridOptions {
  /** The session the rows come from, `null` before it opened. */
  sessionId: () => string | null
  /** A page the backend refused (the session ended under the grid). */
  onError?: (error: SyncError) => void
}

export interface SyncGrid {
  /** The rows, for `ColumnList`. */
  readonly rows: ColumnListWindowedSource<SyncRow>
  readonly count: number
  readonly cursorIndex: number
  readonly selection: ReadonlySet<number>
  isSelected: (index: number) => boolean
  /** Moves the cursor; `extend` selects from the anchor to it, `toggle` adds or drops that one row. */
  setCursor: (index: number, how?: { extend?: boolean; toggle?: boolean }) => void
  /** ⇧↑ / ⇧↓: one row up or down, selecting from the anchor. */
  extend: (delta: -1 | 1) => void
  selectAll: () => void
  /** A new view of `count` rows: the held rows and the selection go; the cursor stays in range. */
  reset: (count: number) => void
  /** The same view, its rows redrawn (an action changed them): reload what's in view. */
  invalidate: () => void
  /** The rows an action applies to: the selection, else the cursor row. Ascending. */
  targetIndexes: () => number[]
  /** A held row, or `undefined` while it's still on its way. */
  rowAt: (index: number) => SyncRow | undefined
  /** Row `index`, loading its page when it isn't held. `undefined` when the backend refused. */
  ensureRow: (index: number) => Promise<SyncRow | undefined>
  /** The visible index of a held row, by its item id, or `-1`. */
  indexOfItem: (itemId: number) => number
  /**
   * The comparison a held row's id belongs to (its page's `generation`), for every row-taking
   * command; `undefined` when the row isn't held.
   */
  generationOf: (itemId: number) => number | undefined
  /** The index of a held row's parent (the nearest row above with less depth), else `null`. */
  parentIndexOf: (index: number) => number | null
  dispose: () => void
}

export function createSyncGrid({ sessionId, onError }: SyncGridOptions): SyncGrid {
  let count = $state(0)
  let cursorIndex = $state(0)
  const selection = new SvelteSet<number>()
  let anchor: number | null = null
  const held = new SvelteMap<number, SyncRow>()
  /** Item id to visible index, for the rows held. */
  const indexes = new SvelteMap<number, number>()
  /** Item id to the comparison its page came from, for the rows held. */
  const comparisons = new SvelteMap<number, number>()
  let generation = 0
  let wanted = { start: 0, end: 0 }
  let inFlight = false
  let disposed = false
  /** Read through a call, so a check after an `await` isn't narrowed by one before it. */
  const isDisposed = (): boolean => disposed

  function firstMissing(start: number, end: number): number | null {
    for (let index = start; index < Math.min(end, count); index++) {
      if (!held.has(index)) return index
    }
    return null
  }

  /** A view newer than the one `asked` was for has replaced it. */
  function isStale(asked: number): boolean {
    return disposed || asked !== generation
  }

  async function fetchPage(from: number, asked: number): Promise<boolean> {
    const id = sessionId()
    if (id === null || disposed) return false
    const size = Math.min(MAX_PAGE, Math.max(1, count - from))
    const answer = await syncGetRows(id, from, size)
    if (isStale(asked)) return false
    if (!answer.ok) {
      onError?.(answer.error)
      return false
    }
    answer.value.rows.forEach((row, offset) => {
      held.set(from + offset, row)
      indexes.set(row.itemId, from + offset)
      comparisons.set(row.itemId, answer.value.generation)
    })
    return true
  }

  async function pull(): Promise<void> {
    if (inFlight || disposed) return
    inFlight = true
    try {
      for (;;) {
        const asked = generation
        const start = Math.max(0, wanted.start - OVERSCAN_ROWS)
        const missing = firstMissing(start, wanted.end + OVERSCAN_ROWS)
        if (missing === null) return
        const landed = await fetchPage(missing, asked)
        // ❗ Only a NEWER VIEW earns another pass. A disposed grid is stale too, but `dispose`
        // emptied `held` and `fetchPage` answers it at once without an IPC, so looping on it
        // spins the microtask queue forever and freezes the webview (#1779).
        if (isDisposed()) return
        if (!landed && !isStale(asked)) return
      }
    } catch (error: unknown) {
      log.warn("Couldn't read the sync grid's rows: {error}", { error })
    } finally {
      inFlight = false
    }
  }

  const rows: ColumnListWindowedSource<SyncRow> = {
    get count() {
      return count
    },
    getRow(index) {
      return held.get(index)
    },
    onRangeChange({ start, end }) {
      wanted = { start, end }
      void pull()
    },
  }

  function selectRange(from: number, to: number): void {
    selection.clear()
    for (let index = Math.min(from, to); index <= Math.max(from, to); index++) selection.add(index)
  }

  function clampedCursor(index: number): number {
    return Math.max(0, Math.min(index, count - 1))
  }

  return {
    rows,
    get count() {
      return count
    },
    get cursorIndex() {
      return cursorIndex
    },
    selection,
    isSelected(index) {
      return selection.has(index)
    },
    setCursor(index, how = {}) {
      if (count === 0) return
      const to = clampedCursor(index)
      if (how.toggle === true) {
        if (selection.size === 0 && to !== cursorIndex) selection.add(cursorIndex)
        if (selection.has(to)) selection.delete(to)
        else selection.add(to)
        anchor = to
      } else if (how.extend === true) {
        anchor ??= cursorIndex
        selectRange(anchor, to)
      } else {
        selection.clear()
        anchor = null
      }
      cursorIndex = to
    },
    extend(delta) {
      if (count === 0) return
      anchor ??= cursorIndex
      cursorIndex = clampedCursor(cursorIndex + delta)
      selectRange(anchor, cursorIndex)
    },
    selectAll() {
      if (count === 0) return
      anchor = 0
      selectRange(0, count - 1)
    },
    reset(next) {
      generation++
      held.clear()
      indexes.clear()
      comparisons.clear()
      selection.clear()
      anchor = null
      count = next
      cursorIndex = next === 0 ? 0 : clampedCursor(cursorIndex)
      void pull()
    },
    invalidate() {
      generation++
      held.clear()
      indexes.clear()
      comparisons.clear()
      void pull()
    },
    targetIndexes() {
      if (selection.size > 0) return [...selection].sort((a, b) => a - b)
      return count === 0 ? [] : [cursorIndex]
    },
    rowAt(index) {
      return held.get(index)
    },
    async ensureRow(index) {
      const have = held.get(index)
      if (have !== undefined) return have
      const from = Math.max(0, index - MAX_PAGE + 1)
      await fetchPage(from, generation)
      return held.get(index)
    },
    indexOfItem(itemId) {
      return indexes.get(itemId) ?? -1
    },
    generationOf(itemId) {
      return comparisons.get(itemId)
    },
    parentIndexOf(index) {
      const row = held.get(index)
      if (row === undefined || row.depth === 0) return null
      for (let at = index - 1; at >= 0; at--) {
        const above = held.get(at)
        if (above === undefined) return null
        if (above.depth < row.depth) return at
      }
      return null
    },
    dispose() {
      disposed = true
      held.clear()
    },
  }
}
