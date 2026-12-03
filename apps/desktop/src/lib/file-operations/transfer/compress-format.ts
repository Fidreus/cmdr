/**
 * The archive formats the Compress dialog can write, and the rules tying one to the
 * target's name.
 *
 * The format is decided by the destination's NAME SUFFIX alone, exactly as Cmdr's reader
 * decides it, so there is no format parameter across IPC. The dialog's zip / 7z toggle
 * only rewrites the suffix, and a typed suffix flips the toggle. Pure: no reactivity.
 */

import type { ToggleGroupOption } from '#lib/ui/ToggleGroup.svelte'

export type CompressFormat = 'zip' | '7z'

export const COMPRESS_FORMATS: readonly CompressFormat[] = ['zip', '7z']

/** The toggle's options: the format names are file formats, so they are their own labels. */
export const COMPRESS_FORMAT_OPTIONS: ToggleGroupOption[] = COMPRESS_FORMATS.map((format) => ({
  value: format,
  label: format,
}))

/** The same options, disabled: while a confirm is on its way the format is settled. */
export const LOCKED_COMPRESS_FORMAT_OPTIONS: ToggleGroupOption[] = COMPRESS_FORMATS.map((format) => ({
  value: format,
  label: format,
  disabled: true,
}))

/** The format a leaf's suffix names (case-insensitive), or `null` for neither. A bare `.zip` / `.7z` counts. */
export function compressFormatFromLeaf(leaf: string): CompressFormat | null {
  const lower = leaf.toLowerCase()
  return COMPRESS_FORMATS.find((format) => lower.endsWith(`.${format}`)) ?? null
}

/** The format the last segment of a path names, or `null`. A trailing slash names no leaf. */
export function compressFormatFromPath(path: string): CompressFormat | null {
  // eslint-disable-next-line cmdr/no-raw-path-arithmetic -- the path box holds a volume-relative path, `/`-led on every volume
  return compressFormatFromLeaf(path.slice(path.lastIndexOf('/') + 1))
}

/** Whether a leaf is a usable archive name: a `.zip` or `.7z` suffix with a name before it. */
export function isValidArchiveLeaf(leaf: string): boolean {
  const format = compressFormatFromLeaf(leaf)
  return format !== null && leaf.length > format.length + 1
}

/**
 * Puts `format`'s suffix on the path's leaf: swaps a trailing `.zip` / `.7z` (case-insensitive)
 * and touches nothing else, or appends the suffix when the leaf has neither. A path with no
 * leaf (empty, or ending in a slash) is returned as is: there's no name to put a suffix on.
 */
export function withArchiveExtension(path: string, format: CompressFormat): string {
  // eslint-disable-next-line cmdr/no-raw-path-arithmetic -- the path box holds a volume-relative path, `/`-led on every volume
  const leafStart = path.lastIndexOf('/') + 1
  const leaf = path.slice(leafStart)
  if (leaf === '') return path
  const current = compressFormatFromLeaf(leaf)
  const stem = current === null ? leaf : leaf.slice(0, leaf.length - current.length - 1)
  return `${path.slice(0, leafStart)}${stem}.${format}`
}
