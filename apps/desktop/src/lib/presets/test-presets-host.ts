/**
 * A plain `PresetsHost` for the shared control's own tests: two presets, spy calls, and the
 * Synchronize folders words (any host's keys would do). No dialog state and no IPC.
 */
import { vi } from 'vitest'
import { SYNC_PRESET_MESSAGES } from '#lib/sync/presets-host.js'
import type { PresetLike } from './preset-menu'
import type { PresetsHost } from './presets-host'

export function testHost(overrides: Partial<PresetsHost<PresetLike>> = {}): PresetsHost<PresetLike> {
  const presets: PresetLike[] = [
    { id: 'p1', name: 'Documents to NAS' },
    { id: 'p2', name: 'Photos' },
  ]
  return {
    presets,
    loadedId: 'p2',
    edited: true,
    matches: () => false,
    presetNamed: (name) => presets.find((p) => p.name.toLowerCase() === name.trim().toLowerCase()),
    load: vi.fn(),
    save: vi.fn(() => Promise.resolve(null)),
    update: vi.fn(() => Promise.resolve()),
    rename: vi.fn(() => Promise.resolve()),
    move: vi.fn(() => Promise.resolve()),
    delete: vi.fn(() => Promise.resolve()),
    commands: { open: 'synchronizeFolders.openPresets', save: 'synchronizeFolders.savePreset' },
    messages: SYNC_PRESET_MESSAGES,
    logFeature: 'presets',
    ...overrides,
  }
}
