/**
 * The live backend state the Settings window renders beside its settings: the mounted volumes
 * (Image indexing's per-network-drive rows, drive names) and image enrichment's progress (the
 * Image indexing panel's progress summary).
 *
 * Both are per-window module state fed by backend events, so a window that never starts them
 * reads them as empty forever. The main window starts them in its own mount; the Settings
 * window starts them here. Both subscribe (no poll) and stop with the window.
 */

import { initVolumeStore, cleanupVolumeStore } from '#lib/stores/volume-store.svelte.js'
import { initMediaEnrichState, destroyMediaEnrichState } from '#lib/indexing/index.js'

/** Starts the volume list and enrichment progress for this window; the returned function stops both. */
export async function initSettingsWindowLiveState(): Promise<() => void> {
  await Promise.all([initVolumeStore(), initMediaEnrichState()])
  return () => {
    cleanupVolumeStore()
    destroyMediaEnrichState()
  }
}
