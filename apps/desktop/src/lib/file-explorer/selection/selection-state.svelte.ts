import { IndexSelection, type SelectionDraft, type SelectionReader } from './index-selection.svelte'
import type { PaneSelection } from '#lib/ipc/bindings.js'

// SAFETY CONTRACT: `rows` is the single source of truth for what files are selected.
// Both the UI (via props, read-only) and file operations (via getSelectedIndices()) read it.
// Every write goes through `rows.mutate`, ONE reactive write per gesture: ❌ never a per-row
// write loop outside it (`index-selection.svelte.ts` says why).

export interface SelectionStateOptions {
  onChanged?: () => void
  /**
   * The first index no gesture may select: a kind's trailing action row
   * (`../views/trailing-row.ts`), which the cursor reaches but which is no entry. Omitted,
   * every index a gesture names is selectable.
   */
  getSelectableEnd?: () => number
}

/** One keyboard Shift press: the cursor's jump, and which way the key points. */
export interface ShiftKeyMove {
  fromIndex: number
  toIndex: number
  /** The intended jump was clamped at a list end, so the landing row is included. */
  overflow: boolean
  /** Down/right/forward is 1. Needed because an overflow press can leave `fromIndex === toIndex`. */
  direction: 1 | -1
  hasParent: boolean
}

/** An unbroken run of keyboard Shift presses, so a press the other way can step back. */
interface KeyboardRun {
  /** The cursor where the run started: stepping back onto it ends the run. */
  start: number
  /** Which way the run grew. */
  dir: 1 | -1
  /** Where the run left the cursor; a press from anywhere else starts a new run. */
  cursor: number
  /** The last press overflowed: the cursor sits ON the run's last row, not one past it. */
  onEdge: boolean
  /** Each touched row's state before the run (first touch wins), for stepping back. */
  prior: Map<number, boolean>
}

export function createSelectionState(options?: SelectionStateOptions) {
  const onChanged = options?.onChanged
  /** Whether a gesture may select `index`: never `..` (index 0 when `hasParent`), never past the entries. */
  const selectable = (index: number, hasParent: boolean) =>
    !(hasParent && index === 0) && index < (options?.getSelectableEnd?.() ?? Number.POSITIVE_INFINITY)

  const rows = new IndexSelection()
  let selectionAnchorIndex = $state<number | null>(null)
  let selectionEndIndex = $state<number | null>(null)
  let isDeselecting = $state(false)
  // Plain (not `$state`): nothing renders it. Any other selection change ends the run.
  let keyRun: KeyboardRun | null = null

  // Get indices in range [a, b] inclusive, skipping ".." entry (index 0 when hasParent)
  function getIndicesInRange(a: number, b: number, hasParent: boolean): number[] {
    const start = Math.min(a, b)
    const end = Math.max(a, b)
    const indices: number[] = []
    for (let i = start; i <= end; i++) {
      // Skip ".." and the trailing row
      if (!selectable(i, hasParent)) continue
      indices.push(i)
    }
    return indices
  }

  // Apply range selection from anchor to end.
  // Handles both selection and deselection modes, including range shrinking.
  // When cursor returns to anchor (newEnd === anchor), nothing is selected.
  function applyRangeSelection(selectedIndices: SelectionDraft, newEnd: number, hasParent: boolean) {
    if (selectionAnchorIndex === null) return

    // When cursor returns to anchor, range is empty (nothing selected)
    const rangeIsEmpty = newEnd === selectionAnchorIndex
    const newRange = rangeIsEmpty ? [] : getIndicesInRange(selectionAnchorIndex, newEnd, hasParent)

    if (isDeselecting) {
      // Deselection mode: remove items in range
      for (const i of newRange) {
        selectedIndices.delete(i)
      }
    } else {
      // Selection mode: add items in range
      for (const i of newRange) {
        selectedIndices.add(i)
      }
    }

    // Handle range shrinking: if old range was larger, clear the difference.
    // A bounds test, ❌ not `newRange.includes`: that made a Shift+click across a big folder quadratic.
    const anchor = selectionAnchorIndex
    const inNewRange = (i: number) => !rangeIsEmpty && i >= Math.min(anchor, newEnd) && i <= Math.max(anchor, newEnd)
    if (selectionEndIndex !== null) {
      const oldRange =
        selectionEndIndex === selectionAnchorIndex
          ? []
          : getIndicesInRange(selectionAnchorIndex, selectionEndIndex, hasParent)
      for (const i of oldRange) {
        if (!inNewRange(i)) {
          if (isDeselecting) {
            // In deselect mode, shrinking means we stop deselecting those items.
            // They stay in whatever state they were before this selection action.
            // Since we track from start, we need to re-add them if they were selected.
            // For simplicity, in deselect mode we just keep them deselected.
          } else {
            // In select mode, shrinking means we deselect the items no longer in range
            selectedIndices.delete(i)
          }
        }
      }
    }

    selectionEndIndex = newEnd
  }

  // Ends the mouse Shift+click gesture only: releasing Shift calls it, and a keyboard run
  // survives that, so ⇧↓ ⇧↓, let go, ⇧↑ still steps back.
  function clearRangeState() {
    selectionAnchorIndex = null
    selectionEndIndex = null
    isDeselecting = false
  }

  // A wholesale selection change ends both gestures.
  function clearGestures() {
    clearRangeState()
    keyRun = null
  }

  function clearSelection() {
    rows.mutate((d) => {
      d.clear()
    })
    clearGestures()
    onChanged?.()
  }

  function toggleAt(index: number, hasParent: boolean): boolean {
    // Can't select ".." or the trailing row
    if (!selectable(index, hasParent)) return false
    keyRun = null

    const result = rows.mutate((d) => {
      if (d.has(index)) {
        d.delete(index)
        return false
      }
      d.add(index)
      return true
    })
    onChanged?.()
    return result
  }

  // Mouse Shift+click: anchor/end/range-shrink semantics.
  // First call drops an anchor at the cursor's prior index and decides "add" vs
  // "remove" once based on whether the anchor was already selected. Subsequent
  // calls re-apply range [anchor, newEnd], including shrinking it back.
  function handleShiftMouseNavigation(newIndex: number, cursorIndex: number, hasParent: boolean) {
    keyRun = null
    // Set anchor if not already set (use current cursor position before moving)
    if (selectionAnchorIndex === null) {
      selectionAnchorIndex = cursorIndex
      // Determine if we're in deselect mode (anchor was already selected)
      isDeselecting = rows.mutate((d) => d.has(cursorIndex))
    }

    // Apply the range selection
    rows.mutate((d) => {
      applyRangeSelection(d, newIndex, hasParent)
    })
    onChanged?.()
  }

  // Keyboard Shift+arrow/Page/Home/End, Brief's Shift+Left/Right. Returns where the cursor
  // lands. Going forward is toggle-and-fill (`toggleAndFill`); a press against the run's
  // direction steps back (`stepBack`). Rule and why: `../DETAILS.md` § User interaction.
  function handleShiftKeyboardNavigation(move: ShiftKeyMove): number {
    // A press from anywhere but where the run left the cursor (a move without Shift, a
    // click) isn't part of the run.
    if (keyRun !== null && keyRun.cursor !== move.fromIndex) keyRun = null
    const landed = rows.mutate((d) =>
      keyRun !== null && move.direction !== keyRun.dir ? stepBack(d, keyRun, move) : startOrGrow(d, move),
    )
    onChanged?.()
    return landed
  }

  function startOrGrow(selectedIndices: SelectionDraft, move: ShiftKeyMove): number {
    const run = keyRun ?? {
      start: move.fromIndex,
      dir: move.direction,
      cursor: move.fromIndex,
      onEdge: false,
      // eslint-disable-next-line svelte/prefer-svelte-reactivity -- bookkeeping nothing renders, like `keyRun` itself
      prior: new Map(),
    }
    keyRun = run
    toggleAndFill(selectedIndices, run, move)
    run.cursor = move.toIndex
    run.onEdge = move.overflow
    return move.toIndex
  }

  // Toggle-and-fill (Total Commander's model):
  //   1. Toggle the item at the cursor's old position.
  //   2. Set every item the cursor jumps over to that toggled state.
  //   3. Include the landing item only when `overflow` (intended jump > actual jump
  //      because we hit a list boundary).
  // `..` (index 0 when hasParent) is never selected; when the cursor sits on it,
  // the fill defaults to "select" so Shift+PgDn / Shift+End from `..` selects.
  // Each row's state before the run is kept (first touch wins) for `stepBack`.
  function toggleAndFill(
    selectedIndices: SelectionDraft,
    run: KeyboardRun,
    { fromIndex, toIndex, overflow, hasParent }: ShiftKeyMove,
  ) {
    const oldIsParent = hasParent && fromIndex === 0
    const target = oldIsParent ? true : !selectedIndices.has(fromIndex)

    const apply = (i: number) => {
      if (!selectable(i, hasParent)) return
      if (!run.prior.has(i)) run.prior.set(i, selectedIndices.has(i))
      if (target) selectedIndices.add(i)
      else selectedIndices.delete(i)
    }

    if (!oldIsParent) apply(fromIndex)

    const step = Math.sign(toIndex - fromIndex)
    if (step !== 0) {
      const endFill = overflow ? toIndex : toIndex - step
      for (let i = fromIndex + step; step > 0 ? i <= endFill : i >= endFill; i += step) {
        if (hasParent && i === 0) continue
        apply(i)
      }
    }
  }

  // A press against the run's direction puts the rows it crosses back the way they were
  // before the run, nearest first, and never touches the row the cursor leaves: an
  // overshoot is undone by one press. After an overflow the cursor sits ON the run's last
  // row, so a fixed-distance step travels one row less (the first ⇧↑ at the list's end
  // unselects that row in place). Reaching the start ends the run; travel past it starts
  // a new run there, going the other way.
  function stepBack(selectedIndices: SelectionDraft, run: KeyboardRun, move: ShiftKeyMove): number {
    const landing = run.onEdge && !move.overflow ? move.toIndex + run.dir : move.toIndex
    const nearest = run.onEdge ? move.fromIndex : move.fromIndex - run.dir
    const stop = run.dir > 0 ? Math.max(landing, run.start) : Math.min(landing, run.start)
    for (let i = nearest; run.dir > 0 ? i >= stop : i <= stop; i -= run.dir) {
      const prior = run.prior.get(i)
      if (prior === true) selectedIndices.add(i)
      else if (prior === false) selectedIndices.delete(i)
    }

    if ((landing - run.start) * run.dir > 0) {
      run.cursor = landing
      run.onEdge = false
      return landing
    }
    keyRun = null
    if (landing === run.start) return landing
    return startOrGrow(selectedIndices, { ...move, fromIndex: run.start, toIndex: landing })
  }

  // `skip`: rows an overlay adds beside real files (`overlay-rows.ts`), left out
  // like `..`, so "select all, copy" means the real files. O(1) at any size: the
  // store's all-except shape.
  function selectAll(hasParent: boolean, effectiveTotalCount: number, skip?: ReadonlySet<number>) {
    const startIndex = hasParent ? 1 : 0 // Skip ".." entry
    rows.mutate((d) => {
      d.selectRange(startIndex, effectiveTotalCount, skip)
    })
    clearGestures()
    onChanged?.()
  }

  function deselectAll() {
    rows.mutate((d) => {
      d.clear()
    })
    clearGestures()
    onChanged?.()
  }

  // Flip every selectable row: selected → unselected and back. `..` (index 0
  // when `hasParent`) stays untouched, mirroring `selectAll`. Indices past
  // `effectiveTotalCount` (stale after a refresh) are dropped rather than kept
  // inverted, so the result is always a subset of the visible rows. `skip` as in
  // `selectAll`: a skipped row ends up unselected.
  function invertSelection(hasParent: boolean, effectiveTotalCount: number, skip?: ReadonlySet<number>) {
    const startIndex = hasParent ? 1 : 0
    rows.mutate((d) => {
      // Inverting nothing is selecting all: keep it O(1).
      if (d.size === 0) {
        d.selectRange(startIndex, effectiveTotalCount, skip)
        return
      }
      const next: number[] = []
      for (let i = startIndex; i < effectiveTotalCount; i++) {
        if (!d.has(i) && !skip?.has(i)) next.push(i)
      }
      d.clear()
      for (const i of next) d.add(i)
    })
    clearGestures()
    onChanged?.()
  }

  // Apply a set of indices (typically from the Selection dialog's matcher) to
  // the selection set without touching the range anchor / end state. The dialog
  // commits matched indices in bulk; the user's existing keyboard/mouse range
  // anchor isn't theirs to disturb.
  //
  // `mode === 'add'`: union the indices into the set.
  // `mode === 'remove'`: subtract them.
  // `..` (index 0 when `hasParent`) is never touched, mirroring `selectAll`.
  //
  // `onChanged?.()` fires exactly once per call, regardless of how many indices
  // change, so the MCP state sync and `selectedCount`-driven UI tick once.
  function applyIndices(idxs: number[], mode: 'add' | 'remove', hasParent: boolean): void {
    keyRun = null
    rows.mutate((d) => {
      for (const i of idxs) {
        if (mode === 'add' && !selectable(i, hasParent)) continue
        if (hasParent && i === 0) continue
        if (mode === 'add') d.add(i)
        else d.delete(i)
      }
    })
    onChanged?.()
  }

  function selectRange(startIndex: number, endIndex: number, hasParent: boolean) {
    const indices = getIndicesInRange(startIndex, endIndex, hasParent)
    rows.mutate((d) => {
      for (const i of indices) d.add(i)
    })
    clearGestures()
    onChanged?.()
  }

  function isAllSelected(hasParent: boolean, effectiveTotalCount: number): boolean {
    const selectableCount = hasParent ? effectiveTotalCount - 1 : effectiveTotalCount
    return rows.size === selectableCount && selectableCount > 0
  }

  function getSelectedIndices(): number[] {
    // Ascending visible-index order = pane sort order (the listing cache is
    // sorted at fetch time). Write ops process this array top-to-bottom, so
    // the user sees files copied/moved/deleted in the order they appear in
    // the pane, regardless of the order they were Cmd+clicked in.
    return rows.sorted()
  }

  /** The selection in the backend mirror's shape (`IndexSelection.toMirror`): never 200k indices for a ⌘A. */
  function getMirrorSelection(): PaneSelection {
    return rows.toMirror()
  }

  /**
   * Installs a selection in the mirror's shape (frontend rows): what a re-sort or the hidden-files
   * toggle answers with. A range and its exceptions stays the store's all-except shape, so ⌘A plus
   * a deselection costs the exceptions, not 200k adds.
   */
  function setMirrorSelection(next: PaneSelection) {
    rows.mutate((d) => {
      if (next.kind === 'rows') {
        d.replace(next.indices)
        return
      }
      d.selectRange(next.start, next.end)
      for (const i of next.except) d.delete(i)
    })
    clearGestures()
    onChanged?.()
  }

  function setSelectedIndices(indices: number[]) {
    rows.mutate((d) => {
      d.replace(indices)
    })
    clearGestures()
    onChanged?.()
  }

  // Rows that left the selection on their own (gradual deselection as an operation finishes
  // each source): one write for the batch, gestures untouched.
  function removeIndices(indices: Iterable<number>) {
    rows.mutate((d) => {
      for (const i of indices) d.delete(i)
    })
    onChanged?.()
  }

  return {
    /** The selected indices, read-only: `.size`, `.has()`, iterate. Write through the gestures below. */
    get selectedIndices(): SelectionReader {
      return rows
    },
    /** Reactive writes so far; tests pin "one write per gesture" with it. */
    get version() {
      return rows.version
    },
    get anchorIndex() {
      return selectionAnchorIndex
    },

    clearSelection,
    toggleAt,
    handleShiftMouseNavigation,
    handleShiftKeyboardNavigation,
    clearRangeState,
    selectAll,
    deselectAll,
    invertSelection,
    selectRange,
    applyIndices,
    isAllSelected,
    getSelectedIndices,
    getMirrorSelection,
    setMirrorSelection,
    setSelectedIndices,
    removeIndices,
  }
}
