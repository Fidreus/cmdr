/**
 * The Tags cell's model: the single source for the cell (`selection/TagsCell.svelte`), its
 * hover and spoken text, and the measurer (`measure-column-widths.ts`), so text and width can't
 * drift apart. The cell draws each tag as a dot (when the tag has a color) and its name; a
 * colorless tag shows its name alone.
 */

import type { TagRef } from '#lib/ipc/bindings.js'
import { formatUnitList } from '#lib/intl/list-format.js'
import { isColoredTag, TAG_DOT_SIZE } from '../selection/tag-dots-utils'

/** Gap between a tag's dot and its name, in CSS px. `TagsCell.svelte` draws with this value. */
export const TAGS_CELL_DOT_GAP = 4
/** Gap between two tags, in CSS px. `TagsCell.svelte` draws with this value. */
export const TAGS_CELL_PART_GAP = 8

export interface TagCellPart {
  /** Color index 1-7 for a colored tag, or `undefined` for a colorless one (no dot). */
  color: number | undefined
  name: string
}

/** The tags as the cell draws them, in the file's own (Finder) order. */
export function tagsCellParts(tags: readonly TagRef[] | undefined): TagCellPart[] {
  return (tags ?? []).map((tag) => ({ color: isColoredTag(tag) ? tag.color : undefined, name: tag.name }))
}

/** The names a screen reader says and the hover shows, every tag, "Red, Work". */
export function tagsCellLabel(parts: readonly TagCellPart[]): string {
  return formatUnitList(parts.map((part) => part.name))
}

/** The names as the cell reads them, space-separated (the row's spoken name keeps visible words bare). */
export function tagsCellVisibleText(parts: readonly TagCellPart[]): string {
  return parts.map((part) => part.name).join(' ')
}

/** The cell's natural width in px: dots, names, and gaps, `measure` being the pane font's text width. */
export function tagsCellWidthPx(parts: readonly TagCellPart[], measure: (text: string) => number): number {
  let width = 0
  parts.forEach((part, i) => {
    if (i > 0) width += TAGS_CELL_PART_GAP
    if (part.color !== undefined) width += TAG_DOT_SIZE + TAGS_CELL_DOT_GAP
    width += measure(part.name)
  })
  return width
}
