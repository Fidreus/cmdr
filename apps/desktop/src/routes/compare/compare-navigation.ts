/**
 * Change-navigation facts: where a jump target sits on an axis, and which lines the block spans
 * for its announcement. The lines named are the left side's, or the right side's for a block that
 * only inserts: the two sides' numbers drift apart, so a range across both would mean nothing.
 */
import type { CompareAxis, CompareChangeTarget, CompareLayout } from '#lib/tauri-commands/index.js'
import type { CompareData } from './compare-data.svelte'
import { lineNumberAt } from './compare-text'

/** How far back a block's last row may walk to find the line a continuation row belongs to. */
const CONTINUATION_WALK = 50

export function rowOnAxis(target: CompareChangeTarget, axis: CompareAxis): number {
  if (axis === 'left') return target.leftRow
  return axis === 'right' ? target.rightRow : target.alignedRow
}

export function totalOnAxis(layout: CompareLayout, axis: CompareAxis): number {
  if (axis === 'left') return layout.leftRows
  return axis === 'right' ? layout.rightRows : layout.alignedRows
}

/** The 1-based lines change `target` spans, fetching what it needs; `null` when they never arrived. */
export async function changeLines(
  data: CompareData,
  layout: CompareLayout,
  target: CompareChangeTarget,
): Promise<{ from: number; to: number } | null> {
  await data.segments.ensure('left', target.leftRow, target.leftRow + 1, layout.leftRows)
  const segment = data.segments.changeSegment(target.change)
  if (!segment) return null
  const side = segment.left.end > segment.left.start ? 'left' : 'right'
  const range = segment[side]
  if (range.end <= range.start) return null
  const lines = data.lines(side)
  await lines.ensure(range.start, 1)
  const lastFrom = Math.max(range.start, range.end - 1 - CONTINUATION_WALK)
  await lines.ensure(lastFrom, range.end - lastFrom)
  const at = (row: number) => lines.getRow(row)
  const from = lineNumberAt(range.start, at, 0)
  const to = lineNumberAt(range.end - 1, at, CONTINUATION_WALK)
  return from === null || to === null ? null : { from, to }
}
