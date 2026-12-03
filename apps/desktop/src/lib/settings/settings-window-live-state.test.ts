/**
 * Pins that the Settings window starts and stops the live volume list and enrichment progress.
 * Regression: it never started them, so Image indexing showed "no network drives" with a share
 * mounted, and its progress summary never appeared.
 */

import { describe, it, expect, vi } from 'vitest'

const { initVolumeStore, cleanupVolumeStore, initMediaEnrichState, destroyMediaEnrichState } = vi.hoisted(() => ({
  initVolumeStore: vi.fn(() => Promise.resolve()),
  cleanupVolumeStore: vi.fn(),
  initMediaEnrichState: vi.fn(() => Promise.resolve()),
  destroyMediaEnrichState: vi.fn(),
}))

vi.mock('#lib/stores/volume-store.svelte.js', () => ({ initVolumeStore, cleanupVolumeStore }))
vi.mock('#lib/indexing/index.js', () => ({ initMediaEnrichState, destroyMediaEnrichState }))

import { initSettingsWindowLiveState } from './settings-window-live-state'

describe('initSettingsWindowLiveState', () => {
  it('subscribes to volumes and enrichment progress, and its teardown stops both', async () => {
    const stop = await initSettingsWindowLiveState()
    expect(initVolumeStore).toHaveBeenCalledOnce()
    expect(initMediaEnrichState).toHaveBeenCalledOnce()
    expect(cleanupVolumeStore).not.toHaveBeenCalled()
    expect(destroyMediaEnrichState).not.toHaveBeenCalled()

    stop()
    expect(cleanupVolumeStore).toHaveBeenCalledOnce()
    expect(destroyMediaEnrichState).toHaveBeenCalledOnce()
  })
})
