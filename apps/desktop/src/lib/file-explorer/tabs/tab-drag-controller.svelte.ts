/**
 * Drag a tab to reorder it, or to move it to the other pane's tab bar.
 *
 * One controller serves both bars, because each `TabBar` sees only its own pane and a
 * drag has to be read from above them. `DualPaneExplorer` owns it, hands each bar its
 * `forPane()` face, and mounts `../reorder-drag/ReorderDragOverlay.svelte`, which draws
 * `view`.
 *
 * The gesture itself (threshold, Escape, the swallowed click, pointer events on `window`
 * and ❌ never HTML5 drag and drop) is `../reorder-drag/pointer-drag-session.ts`, shared
 * with Full view's column header.
 *
 * The controller decides nothing about what a move means. It turns a pointer into a slot
 * (`../reorder-drag/drop-slot.ts`) and hands the drop on; the rules live in `moveTab`. It
 * does read the tab lists, but only to draw an honest preview (no line on a slot that
 * changes nothing, a refusal over a bar that would refuse).
 */

import type { TabId, TabState } from './tab-types'
import { dropSlotAt, resolveDrop, slotLineX, type DropResolution, type ItemSpan } from '../reorder-drag/drop-slot'
import { createPointerDragSession } from '../reorder-drag/pointer-drag-session'
import type { ReorderDragView } from '../reorder-drag/reorder-drag-view'

type PaneId = 'left' | 'right'

/** A tab released on a bar. `toIndex` is the index it holds once moved. */
export interface TabDrop {
  fromPane: PaneId
  tabId: TabId
  toPane: PaneId
  toIndex: number
}

export interface TabDragDeps {
  getTabs: (pane: PaneId) => readonly TabState[]
  maxTabs: number
  /**
   * A release on a bar, unless it would leave the tab where it is. Fires for a drop the
   * bar refuses too (a full pane), so the refusal can be explained.
   */
  onDrop: (drop: TabDrop) => void
}

/** What the overlay draws for the drag in progress. All geometry is in viewport px. */
export interface TabDragView extends ReorderDragView {
  fromPane: PaneId
  tabId: TabId
  /** The bar under the pointer. `null` means a release here cancels. */
  overPane: PaneId | null
}

/** One bar's face of the controller. */
export interface TabBarDrag {
  /** Svelte action for the bar's root element: the drop zone, and where its tabs are measured. */
  attach: (element: HTMLElement) => { destroy: () => void }
  /** A `pointerdown` on one of the bar's tabs. Becomes a drag once the pointer travels. */
  press: (press: { tabId: TabId; label: string; event: PointerEvent }) => void
  /** The tab being dragged, if it's one of this bar's. */
  readonly draggedTabId: TabId | null
  /** A drag is under way, from either bar. */
  readonly isDragging: boolean
}

export interface TabDragController {
  readonly view: TabDragView | null
  forPane: (pane: PaneId) => TabBarDrag
  destroy: () => void
}

/** A pressed tab: not a drag yet, and everything a drag needs to know if it becomes one. */
interface Press {
  pane: PaneId
  tabId: TabId
  label: string
  /** Where inside the tab the pointer took hold, so the ghost doesn't jump to its corner. */
  grabX: number
  grabY: number
  width: number
  height: number
}

interface Target {
  pane: PaneId
  slot: number
  resolution: DropResolution
  line: TabDragView['line']
  barTop: number
}

export function createTabDragController(deps: TabDragDeps): TabDragController {
  const bars: Partial<Record<PaneId, HTMLElement>> = {}
  const session = createPointerDragSession()

  let view = $state<TabDragView | null>(null)

  function targetAt(current: Press, x: number, y: number): Target | null {
    for (const pane of ['left', 'right'] as const) {
      const bar = bars[pane]
      if (!bar) continue
      const rect = bar.getBoundingClientRect()
      if (x < rect.left || x > rect.right || y < rect.top || y > rect.bottom) continue

      const spans: ItemSpan[] = Array.from(bar.querySelectorAll('[role="tab"]'), (tab) => {
        const tabRect = tab.getBoundingClientRect()
        return { left: tabRect.left, right: tabRect.right }
      })
      const slot = dropSlotAt(x, spans)
      const sourceTabs = deps.getTabs(current.pane)
      const resolution = resolveDrop({
        slot,
        sourceIndex: sourceTabs.findIndex((tab) => tab.id === current.tabId),
        targetCount: deps.getTabs(pane).length,
        sameRow: pane === current.pane,
        capacity: deps.maxTabs,
      })
      const line =
        resolution.kind === 'move'
          ? { left: slotLineX(slot, spans, rect.left), top: rect.top, height: rect.height }
          : null
      return { pane, slot, resolution, line, barTop: rect.top }
    }
    return null
  }

  function track(current: Press, x: number, y: number): void {
    const target = targetAt(current, x, y)
    view = {
      fromPane: current.pane,
      tabId: current.tabId,
      label: current.label,
      ghost: {
        left: x - current.grabX,
        top: target ? target.barTop : y - current.grabY,
        width: current.width,
        height: current.height,
      },
      overPane: target?.pane ?? null,
      overTarget: target !== null,
      line: target?.line ?? null,
      refused: target?.resolution.kind === 'refused',
    }
  }

  function drop(current: Press, x: number, y: number): void {
    // Re-read the target at the release point: a fast drag can end between two moves.
    const target = targetAt(current, x, y)
    view = null
    if (!target || target.resolution.kind === 'unchanged') return
    deps.onDrop({
      fromPane: current.pane,
      tabId: current.tabId,
      toPane: target.pane,
      toIndex: target.resolution.kind === 'move' ? target.resolution.toIndex : target.slot,
    })
  }

  function startPress(pane: PaneId, tabId: TabId, label: string, event: PointerEvent): void {
    if (event.button !== 0 || !event.isPrimary) return
    // The close button is its own click target: a press there never drags the tab.
    if (event.target instanceof Element && event.target.closest('.close-btn')) return
    const tabs = deps.getTabs(pane)
    const tab = tabs.find((candidate) => candidate.id === tabId)
    // A pinned tab stays put, and a pane's only tab has nowhere to go: it can't leave its
    // pane and has nothing to reorder against. Neither press ever becomes a drag.
    if (!tab || tab.pinned || tabs.length <= 1) return
    if (!(event.currentTarget instanceof HTMLElement)) return

    const rect = event.currentTarget.getBoundingClientRect()
    const current: Press = {
      pane,
      tabId,
      label,
      grabX: event.clientX - rect.left,
      grabY: event.clientY - rect.top,
      width: rect.width,
      height: rect.height,
    }
    session.begin(event, {
      move: ({ x, y }) => {
        track(current, x, y)
      },
      drop: ({ x, y }) => {
        drop(current, x, y)
      },
      end: () => {
        view = null
      },
    })
  }

  function faceFor(pane: PaneId): TabBarDrag {
    return {
      attach: (element) => {
        bars[pane] = element
        return {
          destroy: () => {
            if (bars[pane] === element) bars[pane] = undefined
          },
        }
      },
      press: ({ tabId, label, event }) => {
        startPress(pane, tabId, label, event)
      },
      get draggedTabId() {
        return view?.fromPane === pane ? view.tabId : null
      },
      get isDragging() {
        return view !== null
      },
    }
  }

  // One face per pane for the controller's whole life, so a bar's prop never changes identity.
  const faces: Record<PaneId, TabBarDrag> = { left: faceFor('left'), right: faceFor('right') }

  return {
    get view() {
      return view
    },
    forPane: (pane) => faces[pane],
    destroy: () => {
      session.destroy()
    },
  }
}
