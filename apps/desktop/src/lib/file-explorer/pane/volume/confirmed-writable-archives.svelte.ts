/**
 * What the backend last said about writing into an archive whose extension the person added
 * (`.ktmod`, Settings › Opening files), by volume and path: a per-session memory of its answer
 * (`archiveWritability`), never a guess. A built-in name's writability is its suffix's
 * (`isWritableArchiveName`); an added one has no format until its bytes are read, so the write
 * gate (`volume-capabilities.ts`) and Enter (`entry-activation.ts`) ask here.
 *
 * Every answer is kept, the read-only and not-an-archive ones too, so a folder named like an
 * added extension or a 7z costs one ask. The listing loader asks again on every load inside such
 * an archive (a refresh included), so a file replaced under the same name (a zip that became a
 * 7z) is answered afresh; an edit to the lists forgets every answer
 * (`archive-extension-overrides.svelte.ts`).
 *
 * Reactive (`SvelteMap`), like `confirmed-sfx-archives.svelte.ts`: a pane already inside the
 * archive must redraw its write affordances when the answer lands. Bounded: the oldest goes first.
 */
import { SvelteMap } from 'svelte/reactivity'
import type { ArchiveWritability } from '#lib/ipc/bindings.js'

const ANSWERS_CAP = 256
const answers = new SvelteMap<string, ArchiveWritability>()

/** One key per volume and path: the same path on two volumes is two files. */
function keyOf(volumeId: string, path: string): string {
  return `${volumeId}\u0000${path}`
}

/** Records the backend's answer about writing into the archive at `path` on `volumeId`. */
export function rememberArchiveWritability(volumeId: string, path: string, answer: ArchiveWritability): void {
  const key = keyOf(volumeId, path)
  // Re-added at the back, so the cap drops the one answered longest ago.
  answers.delete(key)
  answers.set(key, answer)
  if (answers.size > ANSWERS_CAP) {
    const oldest = answers.keys().next().value
    if (oldest !== undefined) answers.delete(oldest)
  }
}

/** The backend's last answer about the archive at `path` on `volumeId`, or `undefined` before one. */
export function archiveWritabilityOf(volumeId: string, path: string): ArchiveWritability | undefined {
  return answers.size > 0 ? answers.get(keyOf(volumeId, path)) : undefined
}

/** Whether the backend confirmed the archive at `path` on `volumeId` as a zip (or a document) this session. */
export function isConfirmedWritableArchive(volumeId: string, path: string): boolean {
  const answer = archiveWritabilityOf(volumeId, path)
  return answer === 'writable' || answer === 'writableDocument'
}

/** Forgets every answer: the lists changed, so a name may mean something else now. */
export function forgetArchiveWritabilities(): void {
  answers.clear()
}

/** Forgets every answer. For tests. */
export function resetWritableArchivesForTests(): void {
  answers.clear()
}
