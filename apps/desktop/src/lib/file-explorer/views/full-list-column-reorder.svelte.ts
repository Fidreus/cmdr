/**
 * Drag a Full-view column header left or right to move the column (#2132). Name stays
 * first; every other shown track moves. Built on the tab drag's shared pieces
 * (`../reorder-drag/`): the gesture, the slot math, and the overlay's view, so a column drag
 * looks and behaves like a tab drag.
 *
 * Geometry comes from the layout (`columnBorders`), not from measuring header buttons, so
 * the slots line up with the rows' tracks exactly, and the header row's rect places them on
 * screen (its `transform` under manual widths included). Nothing changes until the drop,
 * which hands `onMove` the index among the shown columns. `DETAILS.md` § "Reordering columns".
 */

import { dropSlotAt, resolveDrop, slotLineX, type ItemSpan } from '../reorder-drag/drop-slot'
import { createPointerDragSession } from '../reorder-drag/pointer-drag-session'
import type { ReorderDragView } from '../reorder-drag/reorder-drag-view'
import { TRACK_GAP } from './full-list-column-fit'
import type { ColumnId, OptionalColumn } from './full-list-column-model'
import { columnBorders, type ColumnLayout } from './full-list-column-widths'

/** What a press on the header has to land on to grab its column: a sort button or the Git label. */
const GRAB_SELECTOR = '.sortable-header, .header-git'

export interface ColumnReorderDeps {
  /** The header row, whose viewport rect places the tracks on screen. */
  header: () => HTMLElement | null
  layout: () => ColumnLayout
  iconWidth: () => number
  /** The shown tracks after Name, left to right. */
  shown: () => readonly OptionalColumn[]
  /** What the ghost says: the column's header words. */
  label: (column: ColumnId) => string
  /** The columns are the user's to move (a tab's list). */
  enabled: () => boolean
  /** A drop that changes the order: `column` to `toIndex` among the shown columns, counted with it taken out. */
  onMove: (column: OptionalColumn, toIndex: number) => void
}

export interface ColumnReorder {
  readonly view: ReorderDragView | null
  /** The column being dragged, dimmed in its slot; `null` otherwise. */
  readonly dragging: OptionalColumn | null
  /** The header row's `pointerdown`. Becomes a drag once the pointer travels. */
  press: (event: PointerEvent) => void
  destroy: () => void
}

interface Press {
  column: OptionalColumn
  label: string
  /** Where inside the header cell the pointer took hold, so the ghost doesn't jump. */
  grabX: number
  grabY: number
  width: number
  height: number
}

interface Geometry {
  header: DOMRect
  /** Every shown track's span in viewport px, Name first. */
  spans: Partial<Record<ColumnId, ItemSpan>>
}

/** Each track's horizontal extent within the header, from the layout the rows also use. */
function measure(deps: ColumnReorderDeps): Geometry | null {
  const header = deps.header()
  if (!header) return null
  const rect = header.getBoundingClientRect()
  const layout = deps.layout()
  const spans: Partial<Record<ColumnId, ItemSpan>> = {}
  columnBorders(layout, deps.iconWidth()).forEach(({ column, x }, i) => {
    const right = rect.left + x - TRACK_GAP / 2
    spans[column] = { left: right - layout.tracks[i].width, right }
  })
  return { header: rect, spans }
}

/** The track under `x`, each one owning half of the gap on either side. */
function columnAt(layout: ColumnLayout, spans: Partial<Record<ColumnId, ItemSpan>>, x: number): ColumnId | null {
  for (const { column } of layout.tracks) {
    const span = spans[column]
    if (span && x >= span.left - TRACK_GAP / 2 && x <= span.right + TRACK_GAP / 2) return column
  }
  return null
}

export function createColumnReorder(deps: ColumnReorderDeps): ColumnReorder {
  const session = createPointerDragSession()
  let view = $state<ReorderDragView | null>(null)
  let dragging = $state<OptionalColumn | null>(null)

  /** Where a release at `x`, `y` would put the column, and the line that shows it. */
  function targetAt(current: Press, x: number, y: number) {
    const geometry = measure(deps)
    if (!geometry) return null
    const { header, spans } = geometry
    // Forgiving vertically: the header is one short row, so a header's height above or below still counts.
    const slack = header.height
    if (x < header.left || x > header.right || y < header.top - slack || y > header.bottom + slack) return null

    const shown = deps.shown()
    const movable = shown.map((column) => spans[column]).filter((span) => span !== undefined)
    if (movable.length !== shown.length) return null
    const slot = dropSlotAt(x, movable)
    const resolution = resolveDrop({
      slot,
      sourceIndex: shown.indexOf(current.column),
      targetCount: shown.length,
      sameRow: true,
      capacity: Infinity,
    })
    const nameSpan = spans.name
    // Name leads the line math so slot 0 marks the gap after Name, not the first column's edge.
    const lineSpans = nameSpan ? [nameSpan, ...movable] : movable
    const lineSlot = nameSpan ? slot + 1 : slot
    const line =
      resolution.kind === 'move'
        ? { left: slotLineX(lineSlot, lineSpans, header.left), top: header.top, height: header.height }
        : null
    return { resolution, line, headerTop: header.top }
  }

  function track(current: Press, x: number, y: number): void {
    const target = targetAt(current, x, y)
    view = {
      label: current.label,
      ghost: {
        left: x - current.grabX,
        top: target ? target.headerTop : y - current.grabY,
        width: current.width,
        height: current.height,
      },
      overTarget: target !== null,
      line: target?.line ?? null,
      refused: false,
    }
  }

  function drop(current: Press, x: number, y: number): void {
    // Re-read the target at the release point: a fast drag can end between two moves.
    const target = targetAt(current, x, y)
    view = null
    dragging = null
    if (target?.resolution.kind !== 'move') return
    deps.onMove(current.column, target.resolution.toIndex)
  }

  function press(event: PointerEvent): void {
    if (!deps.enabled() || event.button !== 0 || !event.isPrimary) return
    if (!(event.target instanceof Element) || !event.target.closest(GRAB_SELECTOR)) return
    const geometry = measure(deps)
    if (!geometry) return
    const column = columnAt(deps.layout(), geometry.spans, event.clientX)
    const shown = deps.shown()
    // Name stays first, and a lone column has nothing to move past.
    if (column === null || column === 'name' || !shown.includes(column) || shown.length < 2) return
    const span = geometry.spans[column]
    if (!span) return

    const current: Press = {
      column,
      label: deps.label(column),
      grabX: event.clientX - span.left,
      grabY: event.clientY - geometry.header.top,
      width: span.right - span.left,
      height: geometry.header.height,
    }
    session.begin(event, {
      move: ({ x, y }) => {
        dragging = current.column
        track(current, x, y)
      },
      drop: ({ x, y }) => {
        drop(current, x, y)
      },
      end: () => {
        view = null
        dragging = null
      },
    })
  }

  return {
    get view() {
      return view
    },
    get dragging() {
      return dragging
    },
    press,
    destroy: () => {
      session.destroy()
    },
  }
}
