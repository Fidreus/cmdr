/**
 * The live extension lists of the three Enter rows, after the person's edits (Settings › Opening
 * files). The Enter policy reads a row's list here, and setting the edits also hands the backend's
 * view (`toOverrides`) to the boundary checks in `archive-paths.ts`, so the two can't disagree.
 *
 * Reactive (`$state.raw`), so a row's description and anything derived from a path redraw on an
 * edit. Fed from the settings by `settings/archive-extensions-sync.ts`; the defaults until then.
 */
import { setArchiveExtensionOverrides } from '../volume/archive-extension-overrides.svelte'
import {
  mergeExtensions,
  NO_DELTAS,
  toOverrides,
  type ArchiveFormatKey,
  type DeltasByRow,
} from './archive-extension-lists'

function mergeAll(deltas: DeltasByRow): Readonly<Record<ArchiveFormatKey, readonly string[]>> {
  return {
    zip: mergeExtensions('zip', deltas.zip),
    ooxml: mergeExtensions('ooxml', deltas.ooxml),
    bundle: mergeExtensions('bundle', deltas.bundle),
  }
}

let lists = $state.raw(mergeAll(NO_DELTAS))

/** Takes the three rows' stored edits: the rows' lists and the boundary checks follow at once. */
export function applyArchiveExtensionDeltas(deltas: DeltasByRow): void {
  lists = mergeAll(deltas)
  setArchiveExtensionOverrides(toOverrides(deltas))
}

/** A row's extensions now (no dot, lowercase): the built-ins in order, minus removed, plus added. */
export function rowExtensions(row: ArchiveFormatKey): readonly string[] {
  return lists[row]
}
