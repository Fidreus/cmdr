/**
 * The Tags cell's model: the single source for the cell (`selection/TagsCell.svelte`), its
 * hover and spoken text, and the measurer (`measure-column-widths.ts`), so text and width can't
 * drift apart.
 *
 * A tag whose name is one of Finder's seven color names, at that color, carries nothing beyond
 * its color, so it draws as a dot (the same overlapping circles as the Name cell). Every other tag
 * is a named pill, written inside its color (a neutral pill when it has none). The dots come
 * first, then the pills; each group keeps the file's own (Finder) order.
 */

import type { TagRef } from '#lib/ipc/bindings.js'
import { formatUnitList } from '#lib/intl/list-format.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { dotClusterModel, dotClusterWidthPx, isColoredTag } from '../selection/tag-dots-utils'

/** Gap between the dot cluster and the pills, and between two pills, in CSS px. `TagsCell.svelte` draws with it. */
export const TAGS_CELL_PART_GAP = 4
/** A pill's height, in CSS px: a little taller than a 10px dot, centered on the dots' middle line. */
export const TAG_PILL_HEIGHT = 16
/** A pill's padding on each side of its name, inside its 1px border, in CSS px. */
export const TAG_PILL_PADDING_X = 4
/** A pill's border width, in CSS px (the dots' ring). */
export const TAG_PILL_BORDER = 1

/** The English names Finder writes for color index 1-7 (`system_color_name` in `file_system/tags.rs`, plus en-GB's "Grey"). */
const ENGLISH_COLOR_NAMES: Record<number, readonly string[]> = {
  1: ['Gray', 'Grey'],
  2: ['Green'],
  3: ['Purple'],
  4: ['Blue'],
  5: ['Yellow'],
  6: ['Red'],
  7: ['Orange'],
}

/** Per color index, the menu catalog key of its name in the user's language (the exact name Finder shows). */
const LOCALIZED_COLOR_KEYS = {
  1: 'menu.tag.gray',
  2: 'menu.tag.green',
  3: 'menu.tag.purple',
  4: 'menu.tag.blue',
  5: 'menu.tag.yellow',
  6: 'menu.tag.red',
  7: 'menu.tag.orange',
} as const

const normalize = (name: string): string => name.trim().toLocaleLowerCase()

/**
 * Whether the tag is one of Finder's seven system color tags: its color is 1-7 AND its name is that
 * color's system name, in English or in the user's language. Such a tag says nothing its color
 * doesn't. A tag named "Red" at the blue color, or "Work" at red, is a named tag.
 */
export function isSystemColorTag(tag: TagRef): boolean {
  if (!isColoredTag(tag)) return false
  const key = LOCALIZED_COLOR_KEYS[tag.color as keyof typeof LOCALIZED_COLOR_KEYS]
  const names = [...ENGLISH_COLOR_NAMES[tag.color], tString(key)]
  const name = normalize(tag.name)
  return names.some((candidate) => normalize(candidate) === name)
}

export interface TagCellPart {
  /** `dot`: a system color tag, drawn as a circle. `pill`: a named tag, its name inside its color. */
  shape: 'dot' | 'pill'
  /** Color index 1-7, or `undefined` for a colorless tag (a neutral pill). */
  color: number | undefined
  name: string
}

/** The tags as the cell draws them: the dots first, then the pills, each in the file's own (Finder) order. */
export function tagsCellParts(tags: readonly TagRef[] | undefined): TagCellPart[] {
  const parts = (tags ?? []).map((tag): TagCellPart => ({
    shape: isSystemColorTag(tag) ? 'dot' : 'pill',
    color: isColoredTag(tag) ? tag.color : undefined,
    name: tag.name,
  }))
  return [...parts.filter((part) => part.shape === 'dot'), ...parts.filter((part) => part.shape === 'pill')]
}

/** The dot colors, in order (the cluster's input). */
export function tagsCellDotColors(parts: readonly TagCellPart[]): number[] {
  return parts.flatMap((part) => (part.shape === 'dot' && part.color !== undefined ? [part.color] : []))
}

/** The cell's dot cluster, capped like the Name cell's (`dotClusterModel`). */
export function tagsCellDotCluster(parts: readonly TagCellPart[]): ReturnType<typeof dotClusterModel> {
  return dotClusterModel(tagsCellDotColors(parts))
}

/** The names a screen reader says and the hover shows, every tag in the cell's order, "Red, Work". */
export function tagsCellLabel(parts: readonly TagCellPart[]): string {
  return formatUnitList(parts.map((part) => part.name))
}

/** The names as the cell reads them, space-separated (the row's spoken name keeps visible words bare). */
export function tagsCellVisibleText(parts: readonly TagCellPart[]): string {
  return parts.map((part) => part.name).join(' ')
}

/** A pill's width in px: its name, padding, and border, `measure` being the pane font's text width. */
export function tagPillWidthPx(name: string, measure: (text: string) => number): number {
  return measure(name) + 2 * (TAG_PILL_PADDING_X + TAG_PILL_BORDER)
}

/** The cell's natural width in px: the dot cluster, the pills, and the gaps between them. */
export function tagsCellWidthPx(parts: readonly TagCellPart[], measure: (text: string) => number): number {
  const dotCount = tagsCellDotColors(parts).length
  let width = dotClusterWidthPx(dotCount)
  let groups = dotCount > 0 ? 1 : 0
  for (const part of parts) {
    if (part.shape !== 'pill') continue
    if (groups > 0) width += TAGS_CELL_PART_GAP
    width += tagPillWidthPx(part.name, measure)
    groups++
  }
  return width
}
