/**
 * A pane selection in the backend's row numbers, for the commands that read the listing cache
 * (`getListingStats`, the Services push, a re-sort, the hidden-files toggle). Keeps the shape `IndexSelection.toMirror()` chose, so
 * ⌘A over 200k rows, plus any rows taken out since, still travels as a range and its exceptions.
 */

import type { PaneSelection } from '#lib/ipc/bindings.js'

/**
 * Takes the `..` row out of a pane selection when the pane shows one: backend row N is pane row
 * N + 1 then, and `..` has no backend row. Costs the shorter list, never the range.
 */
export function toBackendSelection(selection: PaneSelection, hasParent: boolean): PaneSelection {
  if (!hasParent) return selection
  if (selection.kind === 'rows') {
    return { kind: 'rows', indices: selection.indices.filter((i) => i > 0).map((i) => i - 1) }
  }
  return {
    kind: 'range',
    start: Math.max(0, selection.start - 1),
    end: Math.max(0, selection.end - 1),
    except: selection.except.filter((i) => i > 0).map((i) => i - 1),
  }
}

/**
 * The inverse of `toBackendSelection`: puts the `..` row back in front when the pane shows one,
 * for a selection the backend answered with (a re-sort, the hidden-files toggle). Costs the
 * shorter list, never the range.
 */
export function toFrontendSelection(selection: PaneSelection, hasParent: boolean): PaneSelection {
  if (!hasParent) return selection
  if (selection.kind === 'rows') return { kind: 'rows', indices: selection.indices.map((i) => i + 1) }
  return {
    kind: 'range',
    start: selection.start + 1,
    end: selection.end + 1,
    except: selection.except.map((i) => i + 1),
  }
}

/** Whether a selection names no row. Trusts the shape `toMirror()` builds (exceptions inside the range). */
export function isEmptySelection(selection: PaneSelection): boolean {
  if (selection.kind === 'rows') return selection.indices.length === 0
  return selection.end - selection.start - selection.except.length <= 0
}

/** Every row a selection names, ascending. Expands a range: only for a caller that needs each row anyway. */
export function selectionIndices(selection: PaneSelection): number[] {
  if (selection.kind === 'rows') return selection.indices
  const skip = new Set(selection.except)
  const out: number[] = []
  for (let i = selection.start; i < selection.end; i++) if (!skip.has(i)) out.push(i)
  return out
}
