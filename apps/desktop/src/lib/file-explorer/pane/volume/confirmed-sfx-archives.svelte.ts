/**
 * The `.exe` files the backend's probe confirmed as self-extracting archives, by path: a
 * per-session memory of what the backend said, never a guess. The pure boundary checks in
 * `archive-paths.ts` read it, so `/a/setup.exe` counts as an archive from then on.
 *
 * Reactive (`SvelteSet`): a restored tab already shows a path inside an `.exe` before the
 * listing's probe answers, so the pane's capabilities, derived from its path, must redraw when
 * the answer lands. Bounded: the oldest goes first.
 */
import { SvelteSet } from 'svelte/reactivity'

const CONFIRMED_SFX_CAP = 256
const confirmed = new SvelteSet<string>()

/** Records that the backend confirmed `path` (an `.exe`) as a self-extracting archive. */
export function rememberSfxArchive(path: string): void {
  // Re-added at the back, so the cap drops the one confirmed longest ago.
  confirmed.delete(path)
  confirmed.add(path)
  if (confirmed.size > CONFIRMED_SFX_CAP) {
    const oldest = confirmed.values().next().value
    if (oldest !== undefined) confirmed.delete(oldest)
  }
}

/** Whether the backend confirmed `path` (an `.exe`) as a self-extracting archive this session. */
export function isConfirmedSfxArchive(path: string): boolean {
  return confirmed.size > 0 && confirmed.has(path)
}

/** Forgets every confirmed self-extracting archive. For tests. */
export function resetSfxArchivesForTests(): void {
  confirmed.clear()
}
