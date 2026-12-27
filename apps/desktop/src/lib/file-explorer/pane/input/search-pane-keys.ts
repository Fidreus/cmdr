/**
 * Keyboard side-effects for the search-results snapshot pane. Routes a keydown
 * through the pure `computeSearchPaneKeyAction` dispatcher (in
 * `search-results-keys.ts`) and applies the returned action to pane state.
 * Lifted out of `FilePane.svelte`; splitting the dispatch (pure, already tested)
 * from the effects (this factory) keeps both unit-testable without spinning up
 * the component.
 *
 * The snapshot pane has no `..` row, so selection runs with `hasParent = false`
 * throughout (FilePane bakes that into the injected selection callbacks).
 */

import { openFileViewer } from '#lib/file-viewer/open-viewer.js'
import { claimKey } from '#lib/shortcuts/claim-key.js'
import { openInEditorOrExplain } from '../opening/editor-open'
import type { ShiftKeyMove } from '../../selection/selection-state.svelte'
import { computeSearchPaneKeyAction, type SearchPaneKeyAction } from './search-results-keys'

type MoveCursorAction = Extract<SearchPaneKeyAction, { kind: 'move-cursor' }>

/** Shift-extend keyboard selection args, snapshot-pane semantics (no `hasParent`: no `..` row). */
export type SearchPaneExtendSelectionArgs = Omit<ShiftKeyMove, 'hasParent'>

export interface SearchPaneKeysDeps {
  getCursorIndex: () => number
  /** Move the cursor (scrolls + syncs MCP). */
  setCursorIndex: (index: number) => void
  /** Number of rows in the active snapshot. */
  getSearchResultsCount: () => number
  /** Visible row count for Page Up/Down math. */
  getVisibleItemsCount: () => number
  /** The snapshot entry at an index (for F3/F4 open), or undefined when out of range. */
  getSnapshotEntryAt: (index: number) => { path: string; isDirectory: boolean } | undefined
  /**
   * The volume the snapshot's search covered (`SearchSnapshot.volumeId`). F3 opens
   * against it: the pane's own volume is the virtual `search-results`, and a phone's
   * or share's file opened against `root` answers "not found".
   */
  getSnapshotVolumeId: () => string | undefined
  /** Extend selection across a keyboard jump, snapshot-pane semantics; returns where the cursor lands. */
  extendSelection: (args: SearchPaneExtendSelectionArgs) => number
  /** Toggle selection at an index, snapshot-pane semantics. */
  toggleSelectionAt: (index: number) => void
  /** Open the entry under the cursor (Enter). */
  openCursorItem: () => void
  /** Step into the entry under the cursor, or open it as Enter does (`nav.browseInside`). */
  browseInsideCursorItem: () => void
  /** Reveal the entry under the cursor in its containing folder (`nav.parent`). */
  revealCursorItem: () => void
}

export interface SearchPaneKeys {
  /** Handle one keydown on the search-results pane. */
  handleSearchResultsKeyDown: (e: KeyboardEvent) => void
}

export function createSearchPaneKeys(deps: SearchPaneKeysDeps): SearchPaneKeys {
  /**
   * Hand the cursor's file to the in-app viewer (F3) or default editor (F4), both
   * against the volume the search covered. F4 refuses a file that isn't on the Mac,
   * with a toast (`editor-open.ts`). Directories are no-ops.
   */
  function openSnapshotFileWith(kind: 'viewer' | 'editor'): void {
    const entry = deps.getSnapshotEntryAt(deps.getCursorIndex())
    const volumeId = deps.getSnapshotVolumeId()
    if (!entry || entry.isDirectory || volumeId === undefined) return
    if (kind === 'viewer') {
      void openFileViewer(entry.path, volumeId)
    } else {
      void openInEditorOrExplain(volumeId, entry.path)
    }
  }

  function applySearchPaneMove({ index, overflow, shiftKey, direction }: MoveCursorAction): void {
    // Extend selection across the jump via the same helper the regular pane uses, which
    // decides where the cursor lands. Snapshot panes carry no `..` row (hasParent = false).
    const landed = shiftKey
      ? deps.extendSelection({ fromIndex: deps.getCursorIndex(), toIndex: index, overflow, direction })
      : index
    deps.setCursorIndex(landed)
  }

  function handleSearchResultsKeyDown(e: KeyboardEvent): void {
    const action = computeSearchPaneKeyAction(e, {
      cursorIndex: deps.getCursorIndex(),
      count: deps.getSearchResultsCount(),
      visibleItems: deps.getVisibleItemsCount(),
    })
    if (action === null) return

    // Every action below "handles" the key. Prevent default + stop propagation so
    // the outer document-level dispatch doesn't double-fire (notably Space, which
    // the global selection.toggle case in `command-dispatch.ts` also listens for).
    claimKey(e)

    switch (action.kind) {
      case 'open-cursor':
        deps.openCursorItem()
        return
      case 'browse-inside-cursor':
        deps.browseInsideCursorItem()
        return
      case 'reveal-cursor':
        deps.revealCursorItem()
        return
      case 'view-file':
        openSnapshotFileWith('viewer')
        return
      case 'edit-file':
        openSnapshotFileWith('editor')
        return
      case 'toggle-selection-at-cursor':
        if (deps.getSearchResultsCount() > 0) deps.toggleSelectionAt(deps.getCursorIndex())
        return
      case 'toggle-selection-and-advance':
        if (deps.getSearchResultsCount() > 0) {
          const cursorIndex = deps.getCursorIndex()
          deps.toggleSelectionAt(cursorIndex)
          deps.setCursorIndex(Math.min(cursorIndex + 1, Math.max(0, deps.getSearchResultsCount() - 1)))
        }
        return
      case 'move-cursor':
        applySearchPaneMove(action)
        return
    }
  }

  return { handleSearchResultsKeyDown }
}
