/**
 * Pure model + geometry for the Finder-tag dot cluster (`TagDots.svelte`).
 *
 * Kept free of Svelte/DOM so Vitest can exercise the overflow/cap/colour-mapping
 * logic and the cluster-width math directly. The width constants here are the
 * single source of truth for the FE render; the Brief-mode backend width calc
 * (`src-tauri/src/font_metrics/brief_columns.rs`) mirrors them so a reserved column
 * leaves exactly enough room for the cluster (keep both in sync).
 */

import type { TagRef } from '#lib/ipc/bindings.js'
import { formatUnitList } from '#lib/intl/list-format.js'
import { TAG_COLOR_SUFFIX } from './tag-colors'

/** Diameter of a single dot (border included), in CSS px. */
export const TAG_DOT_SIZE = 10
/** Left-edge advance per overlapping slot (so dots overlap by `SIZE - OFFSET`). */
export const TAG_DOT_OVERLAP_OFFSET = 5
/** Extra width the `+N` chip claims over a plain dot (room for two digits). */
export const TAG_CHIP_EXTRA = 8
/** Gap between the filename and the first dot. */
export const TAG_CLUSTER_GAP = 5
/** Colored-tag count at or below which every tag gets its own dot. */
export const TAG_MAX_DOTS = 3
/** Dots shown before the `+N` chip once the count exceeds `TAG_MAX_DOTS`. */
export const TAG_DOTS_BEFORE_CHIP = 2

/** A colored tag has an index in 1-7; index 0 (colourless) renders no dot. */
export function isColoredTag(tag: TagRef): boolean {
  return tag.color >= 1 && tag.color <= 7
}

/** CSS `var(--color-tag-*)` reference for a colour index, or `undefined` if out of range. */
export function tagColorVar(color: number): string | undefined {
  const token = TAG_COLOR_SUFFIX[color]
  return token ? `var(--color-tag-${token})` : undefined
}

export interface DotClusterModel {
  /** Dots to render, leftmost first, each carrying its colour index (1-7). */
  dots: { color: number }[]
  /** When > 0, render a `+N` chip after the dots; `N` is this value. */
  overflowCount: number
}

export interface TagDotsModel extends DotClusterModel {
  /** Comma-separated tag names (ALL tags, including colourless) for a11y/hover. */
  label: string
}

/**
 * Caps a list of dot colors (each 1-7) into the cluster: up to `TAG_MAX_DOTS` show that many dots;
 * beyond that, `TAG_DOTS_BEFORE_CHIP` dots plus a chip reading `+(count - TAG_DOTS_BEFORE_CHIP)`.
 * The Name cell and the Tags column draw the same cluster from this one function.
 */
export function dotClusterModel(colors: readonly number[]): DotClusterModel {
  if (colors.length <= TAG_MAX_DOTS) {
    return { dots: colors.map((color) => ({ color })), overflowCount: 0 }
  }
  return {
    dots: colors.slice(0, TAG_DOTS_BEFORE_CHIP).map((color) => ({ color })),
    overflowCount: colors.length - TAG_DOTS_BEFORE_CHIP,
  }
}

/**
 * Reduces a file's tags to the Name cell's dot cluster: every colored tag (a named one too, in its
 * own color) is a dot, colourless ones aren't. `label` lists ALL tag names, colourless included,
 * so the hover and the screen reader say what the dots (and the `+N` chip) stand for.
 */
export function tagDotsModel(tags: TagRef[] | undefined): TagDotsModel {
  const all = tags ?? []
  const label = formatUnitList(all.map((t) => t.name))
  return { ...dotClusterModel(all.filter(isColoredTag).map((t) => t.color)), label }
}

/** Pixel width of the dot cluster alone (overlapping slots plus the optional chip); 0 for no dots. */
export function dotClusterWidthPx(count: number): number {
  if (count <= 0) return 0
  const slots = Math.min(count, TAG_MAX_DOTS)
  const hasChip = count > TAG_MAX_DOTS
  return TAG_DOT_SIZE + (slots - 1) * TAG_DOT_OVERLAP_OFFSET + (hasChip ? TAG_CHIP_EXTRA : 0)
}

/**
 * Pixel width the dot cluster reserves to the right of the filename, as a pure
 * function of the colored-tag count (gap + overlapping slots + optional chip).
 * Returns 0 when there are no colored tags. Mirrored by the Brief backend width
 * calc so reserved columns don't clip the cluster.
 */
export function tagClusterWidthPx(coloredCount: number): number {
  if (coloredCount <= 0) return 0
  return TAG_CLUSTER_GAP + dotClusterWidthPx(coloredCount)
}

/** Colored-tag count for an entry's tags (drives `tagClusterWidthPx`). */
export function coloredTagCount(tags: TagRef[] | undefined): number {
  return (tags ?? []).filter(isColoredTag).length
}
