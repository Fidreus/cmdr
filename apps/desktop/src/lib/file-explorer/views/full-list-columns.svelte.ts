/**
 * Full view's column grid for one mounted list: which columns show (the tab's
 * toggles, narrowed to what the rows carry and, in auto, to what fits the pane),
 * which widths render (the tab's manual tracks, a drag's in-flight ones, or
 * auto's shrink-wrap), the grid template, the header's resize handles, and the
 * "Automatic column widths" and per-column switches. `FullList` hands in its
 * live inputs as getters and renders what comes back; the registry is
 * `full-list-column-model.ts`, the math `full-list-column-widths.ts` and
 * `full-list-column-fit.ts`, the drag `full-list-column-resize.svelte.ts`.
 */

import {
  autoColumnWidths,
  columnBorders,
  layoutColumns,
  renderedWidths,
  storedWidths,
  withLegacyTracks,
  type AutoColumnWidths,
  type ColumnLayout,
  type ColumnWidthsState,
  type ManualColumnWidths,
  type PresentColumns,
} from './full-list-column-widths'
import {
  DEFAULT_COLUMN_ORDER,
  DEFAULT_VISIBLE,
  moveColumnAmong,
  orderedColumns,
  renameSlotCovers,
  withColumnVisible,
  type ColumnId,
  type ColumnOrder,
  type OptionalColumn,
  type ToggleableColumn,
  type VisibleColumns,
} from './full-list-column-model'
import { fitFullListColumns, wantedColumns } from './full-list-column-fit'
import { createColumnResize, type ColumnResize } from './full-list-column-resize.svelte'
import type { ColumnMinWidths } from './measure-column-widths'
import type { ColumnResizeHandle } from './FullListHeader.svelte'

/** What the rows can fill, independent of the tab's toggles (`wantedColumns`). */
export interface ColumnData {
  hasDates: boolean
  hasSizes: boolean
  /** The `listing.showExtensionInName` SETTING (never the fitted Ext). */
  showExtensionInName: boolean
  /** The Git status column is on and the folder is in a worktree. */
  git: boolean
}

export interface FullListColumnsDeps {
  /** The tab's widths (stored at scale 1); `undefined` is auto. */
  state: () => ColumnWidthsState | undefined
  /** Makes `next` the tab's widths. Absent: the widths aren't the user's (search results), no handles. */
  onChange: () => ((next: ColumnWidthsState) => void) | undefined
  /** The tab's toggled-on columns; `undefined` is `DEFAULT_VISIBLE`. */
  visible: () => VisibleColumns | undefined
  /** Makes `next` the tab's visible columns. Absent: the list isn't a tab's (search results), toggles do nothing. */
  onVisibleChange: () => ((next: VisibleColumns) => void) | undefined
  /** The tab's order for the tracks after Name; `undefined` is `DEFAULT_COLUMN_ORDER`. */
  order: () => ColumnOrder | undefined
  /** Makes `next` the tab's order. Absent: the list isn't a tab's (search results), nothing reorders. */
  onOrderChange: () => ((next: ColumnOrder) => void) | undefined
  data: () => ColumnData
  /** The effective text scale. */
  scale: () => number
  /** The scroller's `clientWidth`. */
  rowAreaWidth: () => number
  iconWidth: () => number
  /** The measured auto widths plus the Git track's. */
  auto: () => AutoColumnWidths
  /**
   * The widths the narrow-pane fit reads: `auto` latched so a scroll never pops a column
   * (`FullList`'s `fitWidths`), measured with the SETTING, never the fitted layout.
   */
  fitWidths: () => AutoColumnWidths
  minWidths: () => ColumnMinWidths
  /** The widest visible Name (a Name border double-click). */
  fitName: () => number
}

export interface FullListColumns {
  /** Whether the user may drag the borders. */
  readonly resizable: boolean
  /** Whether manual widths render (the tab's, or a drag's from auto). */
  readonly isManual: boolean
  /** The tab's toggled-on columns (the menus' checks). */
  readonly visible: VisibleColumns
  /** The tracks the row draws: the toggles, what the rows carry, and (auto only) the fit. */
  readonly present: PresentColumns
  readonly layout: ColumnLayout
  /** The header's handles, or `undefined` where the widths aren't the user's. */
  readonly resizeHandles: ColumnResizeHandle[] | undefined
  readonly resize: ColumnResize
  /** "Automatic column widths": `true` back to auto, `false` manual from what's on screen. */
  setAuto: (auto: boolean) => void
  /** Shows or hides a toggleable column in the tab. */
  setVisible: (column: ToggleableColumn, on: boolean) => void
  /** Whether the user may move the columns (a tab's list; search results can't). */
  readonly reorderable: boolean
  /** The tracks after Name the row draws, left to right (`present` in the tab's order). */
  readonly shownOrder: readonly OptionalColumn[]
  /** The tracks after Name the rename field spans with Name (`renameSlotCovers`). */
  readonly renameCovers: readonly OptionalColumn[]
  /**
   * Moves a shown column to index `toIndex` among the shown columns (counted with it taken
   * out). True when the order changed. A no-op where the list isn't reorderable.
   */
  moveColumn: (column: OptionalColumn, toIndex: number) => boolean
}

export function createFullListColumns(deps: FullListColumnsDeps): FullListColumns {
  const resizable = $derived(deps.onChange() !== undefined)
  const state = $derived(deps.state())
  const visible = $derived(deps.visible() ?? DEFAULT_VISIBLE)
  const committed = $derived(
    resizable && state?.mode === 'manual' ? renderedWidths(state.widths, deps.scale()) : undefined,
  )

  // Every manual write passes here: stored at scale 1, with the tracks older builds require.
  const commit = (widths: ManualColumnWidths): void => {
    const scale = deps.scale()
    const stored = storedWidths(withLegacyTracks(widths, deps.auto()), scale)
    deps.onChange()?.({ mode: 'manual', widths: stored })
  }

  const resize = createColumnResize({
    layout: () => layout,
    manual: () => committed,
    auto: deps.auto,
    minWidths: deps.minWidths,
    fitWidth: (column: ColumnId) => (column === 'name' ? deps.fitName() : deps.auto()[column]),
    commit,
  })

  const manual = $derived(resize.override ?? committed)
  const wanted = $derived(wantedColumns({ visible, ...deps.data() }))
  const present = $derived(
    manual !== undefined
      ? // Manual tracks never drop: the list scrolls sideways instead.
        wanted
      : fitFullListColumns({
          rowAreaWidth: deps.rowAreaWidth(),
          iconWidth: deps.iconWidth(),
          wanted,
          widths: deps.fitWidths(),
          scale: deps.scale(),
        }),
  )
  const order = $derived(deps.order() ?? DEFAULT_COLUMN_ORDER)
  const reorderable = $derived(deps.onOrderChange() !== undefined)
  const shownOrder = $derived(orderedColumns(order, present))
  const renameCovers = $derived(renameSlotCovers(shownOrder))
  const layout = $derived(
    layoutColumns({
      rowAreaWidth: deps.rowAreaWidth(),
      iconWidth: deps.iconWidth(),
      present,
      auto: deps.auto(),
      manual,
      order,
    }),
  )
  const resizeHandles = $derived.by((): ColumnResizeHandle[] | undefined => {
    if (!resizable) return undefined
    const min = deps.minWidths()
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- a throwaway lookup inside one derivation, never read reactively
    const widths = new Map(layout.tracks.map((t) => [t.column, t.width]))
    return columnBorders(layout, deps.iconWidth()).map(({ column, x }) => ({
      column,
      x,
      width: widths.get(column) ?? 0,
      min: min[column],
    }))
  })

  function setAuto(auto: boolean): void {
    const isAuto = manual === undefined
    if (!resizable || auto === isAuto) return
    if (auto) deps.onChange()?.(autoColumnWidths())
    else commit(resize.currentWidths())
  }

  function setVisible(column: ToggleableColumn, on: boolean): void {
    if (visible.has(column) === on) return
    deps.onVisibleChange()?.(withColumnVisible(visible, column, on))
  }

  function moveColumn(column: OptionalColumn, toIndex: number): boolean {
    const onOrderChange = deps.onOrderChange()
    if (onOrderChange === undefined || !shownOrder.includes(column)) return false
    const next = moveColumnAmong(order, shownOrder, column, toIndex)
    if (next.every((c, i) => c === order[i])) return false
    onOrderChange(next)
    return true
  }

  return {
    get resizable() {
      return resizable
    },
    get isManual() {
      return manual !== undefined
    },
    get visible() {
      return visible
    },
    get present() {
      return present
    },
    get layout() {
      return layout
    },
    get resizeHandles() {
      return resizeHandles
    },
    resize,
    setAuto,
    setVisible,
    get reorderable() {
      return reorderable
    },
    get shownOrder() {
      return shownOrder
    },
    get renameCovers() {
      return renameCovers
    },
    moveColumn,
  }
}
