/**
 * Keeps the View menu's Full-view column rows on the focused pane's active tab:
 * "Automatic column widths" (#804) and View > Columns' four checks.
 *
 * ONE `$effect` per row family reads the focused tab and pushes on change, deduped,
 * so focus, tab switch, pane swap, and every path that flips them (a border drag, a
 * command, the header popup, a menu pick) reach the menu through one derivation.
 * Whether the rows are enabled is the focused-pane gate's
 * (`volume/focused-pane-availability.svelte.ts`, which reads the `focusedPane…` answers).
 *
 * Main window only: it's the only window with panes. A language rebuild of the bar
 * needs no re-push: Rust re-applies what it was last told.
 */

import { updateAutoColumnWidthsMenu, updateVisibleColumnsMenu } from '#lib/tauri-commands/index.js'
import { getAppLogger } from '#lib/logging/logger.js'
import type { HeaderColumns } from '#lib/ipc/bindings.js'
import { isSnapshotPath } from '../navigation/real-folder-history'
import { getActiveTab } from '../tabs/tab-state-manager.svelte'
import type { TabState } from '../tabs/tab-types'
import { serializeVisibleColumns, type VisibleColumns } from '../views/full-list-column-model'
import { explorerState } from './explorer-state.svelte'

const log = getAppLogger('fileExplorer')

/** Whether a tab's Full-view columns are the user's to set: Full view of a file pane, not Brief or a search snapshot. */
function ownsFullColumns(tab: Pick<TabState, 'viewMode' | 'path'>): boolean {
  return tab.viewMode === 'full' && !isSnapshotPath(tab.path)
}

/**
 * A tab's "Automatic column widths" state where its widths are the user's to set, else
 * `null` (Brief view, a search-results pane). The header popup, the View menu, and the
 * command all read this one answer.
 */
export function autoColumnWidthsOf(tab: Pick<TabState, 'viewMode' | 'path' | 'columnWidths'>): boolean | null {
  return ownsFullColumns(tab) ? tab.columnWidths.mode === 'auto' : null
}

/** A tab's visible columns where they're the user's to set, else `null` (same rule as `autoColumnWidthsOf`). */
export function visibleColumnsOf(tab: Pick<TabState, 'viewMode' | 'path' | 'visibleColumns'>): VisibleColumns | null {
  return ownsFullColumns(tab) ? tab.visibleColumns : null
}

/** What the header popup's column rows show for a tab, or `null` where it leaves them out (same rule). */
export function headerColumnsOf(
  tab: Pick<TabState, 'viewMode' | 'path' | 'columnWidths' | 'visibleColumns'>,
): HeaderColumns | null {
  if (!ownsFullColumns(tab)) return null
  return { autoWidths: tab.columnWidths.mode === 'auto', visible: serializeVisibleColumns(tab.visibleColumns) }
}

const focusedTab = (): TabState => getActiveTab(explorerState.getTabMgr(explorerState.getFocusedPane()))

/** The focused pane's state (`autoColumnWidthsOf`). Reactive. */
export function focusedPaneAutoColumnWidths(): boolean | null {
  return autoColumnWidthsOf(focusedTab())
}

/** The focused pane's visible columns (`visibleColumnsOf`). Reactive. */
export function focusedPaneVisibleColumns(): VisibleColumns | null {
  return visibleColumnsOf(focusedTab())
}

let stopSync: (() => void) | null = null

/**
 * Starts pushing the focused tab's column state to the View menu, and returns the stop
 * function. Idempotent (HMR re-runs main-window startup). Outside Full view the rows grey
 * and keep showing the tab's last state.
 */
export function startFullColumnsMenuSync(): () => void {
  if (stopSync) return stopSync

  const dispose = $effect.root(() => {
    let lastAuto: boolean | null = null
    $effect(() => {
      const checked = focusedTab().columnWidths.mode === 'auto'
      if (checked === lastAuto) return
      lastAuto = checked
      void updateAutoColumnWidthsMenu(checked).catch((err: unknown) => {
        // The check stays where it was; the toggle itself still works.
        log.warn("Couldn't update View > Automatic column widths' check: {error}", { error: err })
      })
    })

    let lastVisible: string | null = null
    $effect(() => {
      const columns = serializeVisibleColumns(focusedTab().visibleColumns)
      const key = columns.join(',')
      if (key === lastVisible) return
      lastVisible = key
      void updateVisibleColumnsMenu(columns).catch((err: unknown) => {
        log.warn("Couldn't update View > Columns' checks: {error}", { error: err })
      })
    })
  })

  stopSync = () => {
    dispose()
    stopSync = null
  }
  return stopSync
}
