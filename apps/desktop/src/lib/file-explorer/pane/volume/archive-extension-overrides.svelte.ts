/**
 * The person's edits to the archive suffix table (Settings › Opening files), in the backend's
 * shape: extensions added beyond the built-ins, and built-ins removed. The pure boundary checks in
 * `archive-paths.ts` read it, so `/a/mod.ktmod/inner` crosses an archive once `.ktmod` is added.
 *
 * Reactive (`$state.raw`): a pane's capabilities derive from its path, so a list edit redraws
 * them. Set from the settings (`settings/archive-extensions-sync.ts`), never computed here.
 */
import type { ArchiveExtensionOverrides } from '#lib/tauri-commands/index.js'

const NO_OVERRIDES: ArchiveExtensionOverrides = Object.freeze({ added: [], removed: [] })

let overrides = $state.raw<ArchiveExtensionOverrides>(NO_OVERRIDES)

/** Replaces the overrides. Each list is lowercase, with no leading dot. */
export function setArchiveExtensionOverrides(next: ArchiveExtensionOverrides): void {
  overrides = next
}

/** The current overrides; the same object until the next `setArchiveExtensionOverrides`. */
export function archiveExtensionOverrides(): ArchiveExtensionOverrides {
  return overrides
}

/** Back to the built-in table. For tests. */
export function resetArchiveExtensionOverridesForTests(): void {
  overrides = NO_OVERRIDES
}
