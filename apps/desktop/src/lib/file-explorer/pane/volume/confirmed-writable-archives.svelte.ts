/**
 * The archives with a person-added extension (`.ktmod`, Settings › Opening files) whose bytes the
 * backend confirmed as zip, by path: a per-session memory of what the backend said, never a guess.
 * A built-in name's writability is its suffix's (`isWritableArchiveName`); an added one has no
 * format until its bytes are read, so the write gate (`volume-capabilities.ts`) asks here.
 *
 * Reactive (`SvelteSet`), like `confirmed-sfx-archives.svelte.ts`: a pane already inside the
 * archive must redraw its write affordances when the answer lands. Bounded: the oldest goes first.
 *
 * Filled by the listing loader: entering a path inside such an archive asks the backend
 * (`archiveWritability`, which answers from the format it registered the archive with).
 */
import { SvelteSet } from 'svelte/reactivity'

const CONFIRMED_WRITABLE_CAP = 256
const confirmed = new SvelteSet<string>()

/** Records that the backend confirmed `path`, an archive with an added extension, as a zip. */
export function rememberWritableArchive(path: string): void {
  // Re-added at the back, so the cap drops the one confirmed longest ago.
  confirmed.delete(path)
  confirmed.add(path)
  if (confirmed.size > CONFIRMED_WRITABLE_CAP) {
    const oldest = confirmed.values().next().value
    if (oldest !== undefined) confirmed.delete(oldest)
  }
}

/** Whether the backend confirmed `path` (an archive with an added extension) as a zip this session. */
export function isConfirmedWritableArchive(path: string): boolean {
  return confirmed.size > 0 && confirmed.has(path)
}

/** Forgets every confirmed archive. For tests. */
export function resetWritableArchivesForTests(): void {
  confirmed.clear()
}
