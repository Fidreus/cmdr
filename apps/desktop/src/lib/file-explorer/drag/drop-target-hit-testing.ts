import type { TabId } from '../tabs/tab-types'

/** Resolved drop target: a folder row, an inactive tab, or the pane itself. */
export type DropTarget =
  | { type: 'folder'; path: string; element: HTMLElement; paneId: 'left' | 'right' }
  | { type: 'tab'; tabId: TabId; element: HTMLElement; paneId: 'left' | 'right' }
  | { type: 'pane'; paneId: 'left' | 'right' }

/**
 * Resolves the drop target at (x, y) using the browser's hit-testing.
 * Over a directory row with `data-drop-target-path`: that folder. Over a tab
 * (`data-drop-tab-id`): that tab, or its pane when it's the active one, whose folder the
 * pane shows. Otherwise the pane.
 * Returns null outside both panes, and over a `data-no-drop-target` control (the "+" button).
 */
export function resolveDropTarget(
  x: number,
  y: number,
  leftPaneEl: HTMLElement | undefined,
  rightPaneEl: HTMLElement | undefined,
): DropTarget | null {
  // Past the divider's unpainted grab areas, which overhang the panes: a drop there means the
  // row or footer under them.
  const el = document.elementsFromPoint(x, y).find((hit) => !hit.closest('.pane-resizer'))
  if (!el) return null

  // Determine which pane contains the element
  let paneId: 'left' | 'right' | null = null
  if (leftPaneEl?.contains(el)) paneId = 'left'
  else if (rightPaneEl?.contains(el)) paneId = 'right'
  if (!paneId) return null

  if (el.closest('[data-no-drop-target]')) return null

  const tab = el.closest<HTMLElement>('[data-drop-tab-id]')
  const tabId = tab?.getAttribute('data-drop-tab-id')
  if (tab && tabId) {
    const isActive = tab.getAttribute('aria-selected') === 'true'
    return isActive ? { type: 'pane', paneId } : { type: 'tab', tabId, element: tab, paneId }
  }

  // Walk up to the closest .file-entry and check for the drop target attribute
  const fileEntry = el.closest('.file-entry')
  if (fileEntry) {
    const dropPath = fileEntry.getAttribute('data-drop-target-path')
    if (dropPath) {
      return { type: 'folder', path: dropPath, element: fileEntry as HTMLElement, paneId }
    }
  }

  return { type: 'pane', paneId }
}
