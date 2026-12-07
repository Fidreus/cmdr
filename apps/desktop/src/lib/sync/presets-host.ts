/**
 * Synchronize folders' side of the shared Presets control (`#lib/presets/PresetsControl.svelte`):
 * its presets (both folders, the mode, and the options), calls, keys
 * (`synchronizeFolders.openPresets` / `synchronizeFolders.savePreset`), and words.
 */

import type { PresetsHost, PresetsMessages } from '#lib/presets/presets-host.js'
import type { SyncPreset } from '#lib/tauri-commands/sync.js'
import type { SyncState } from './sync-state.svelte'

export const SYNC_PRESET_MESSAGES: PresetsMessages = {
  title: 'sync.presets.title',
  edited: 'sync.presets.edited',
  tooltip: 'sync.presets.tooltip',
  saved: 'sync.presets.saved',
  saveAs: 'sync.presets.saveAs',
  rename: 'sync.presets.rename',
  update: 'sync.presets.update',
  moveUp: 'sync.presets.moveUp',
  moveDown: 'sync.presets.moveDown',
  delete: 'sync.presets.delete',
  name: 'sync.presets.name',
  saveTitle: 'sync.presets.saveTitle',
  renameTitle: 'sync.presets.renameTitle',
  save: 'sync.presets.save',
  renameConfirm: 'sync.presets.renameConfirm',
  replace: 'sync.presets.replace',
  clash: 'sync.presets.clash',
  listFull: 'sync.presets.listFull',
}

export function syncPresetsHost(tool: SyncState): PresetsHost<SyncPreset> {
  return {
    get presets() {
      return tool.presets
    },
    get loadedId() {
      return tool.loadedPresetId
    },
    get edited() {
      return tool.loadedPresetEdited
    },
    matches: (preset) => tool.presetMatchesHere(preset),
    presetNamed: (name) => tool.presetNamed(name),
    load: (id) => tool.loadPreset(id),
    save: (name) => tool.savePreset(name),
    update: (id) => tool.updatePreset(id),
    rename: ({ id, name }) => tool.renamePreset(id, name),
    move: ({ id, direction }) => tool.movePreset(id, direction),
    delete: (id) => tool.deletePreset(id),
    commands: { open: 'synchronizeFolders.openPresets', save: 'synchronizeFolders.savePreset' },
    messages: SYNC_PRESET_MESSAGES,
    logFeature: 'sync',
  }
}
