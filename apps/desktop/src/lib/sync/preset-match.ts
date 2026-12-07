/**
 * Whether a saved sync preset already holds the dialog's settings. It drives the Presets button's
 * "(edited)" and greys a preset's Update in the shared control (`#lib/presets/PresetsControl.svelte`),
 * as Multi-rename's `specsEqual` does. Pure.
 */

import type { CompareOptions, SyncLocation, SyncPreset } from '#lib/tauri-commands/sync.js'

function sameLocation(a: SyncLocation | null | undefined, b: SyncLocation | null | undefined): boolean {
  if (a == null || b == null) return a == null && b == null
  return a.volumeId === b.volumeId && a.path === b.path
}

function samePatterns(a: readonly string[] | undefined, b: readonly string[] | undefined): boolean {
  const left = a ?? []
  const right = b ?? []
  return left.length === right.length && left.every((pattern, i) => pattern === right[i])
}

/**
 * Whether `saved` holds what saving `here` would: the same folders, mode, and options, a missing
 * option read as its default. Field by field, so a preset back from the backend (its own key
 * order) still matches. The id and name don't count.
 */
export function presetMatches(saved: SyncPreset, here: SyncPreset, defaults: Required<CompareOptions>): boolean {
  if (!sameLocation(saved.left, here.left) || !sameLocation(saved.right, here.right) || saved.mode !== here.mode) {
    return false
  }
  const a = { ...defaults, ...saved.options }
  const b = { ...defaults, ...here.options }
  const scalars = (Object.keys(defaults) as (keyof CompareOptions)[]).filter((field) => field !== 'filter')
  return (
    scalars.every((field) => a[field] === b[field]) &&
    samePatterns(a.filter.include, b.filter.include) &&
    samePatterns(a.filter.exclude, b.filter.exclude)
  )
}
