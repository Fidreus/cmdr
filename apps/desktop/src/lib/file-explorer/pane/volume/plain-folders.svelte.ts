/**
 * The real folders whose names say something else: a folder called `old.tar`, or a
 * `Browse snapshots` outside a restic repo. By path, a per-session memory of what the backend said
 * (`isPlainFolder`), never a guess. The name checks (`archive-paths.ts`,
 * `../../restic/path-detection.ts`) read it, so a pane in such a folder takes writes like any other.
 *
 * The listing loader asks on every load inside one, a refresh included, so an archive that took a
 * folder's place is an archive again. Reactive (`SvelteSet`): the pane's capabilities, derived from
 * its path, redraw when the answer lands. Bounded: the oldest goes first.
 */
import { SvelteSet } from 'svelte/reactivity'

const PLAIN_FOLDERS_CAP = 256
const plain = new SvelteSet<string>()

/** Records whether the backend found a real folder at `path`. */
export function rememberPlainFolder(path: string, isPlain: boolean): void {
  // Re-added at the back, so the cap drops the one answered longest ago.
  plain.delete(path)
  if (!isPlain) return
  plain.add(path)
  if (plain.size > PLAIN_FOLDERS_CAP) {
    const oldest = plain.values().next().value
    if (oldest !== undefined) plain.delete(oldest)
  }
}

/** Whether the first `count` of `segments` name a folder the backend found to be a real one. */
export function isKnownPlainFolder(segments: readonly string[], count: number): boolean {
  return plain.size > 0 && plain.has(segments.slice(0, count).join('/'))
}

/** Forgets every answer. For tests. */
export function resetPlainFoldersForTests(): void {
  plain.clear()
}
