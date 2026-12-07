/**
 * The Multi-rename sheet's side of the shared Presets control (`#lib/presets/PresetsControl.svelte`):
 * its presets, calls, keys (`multiRename.openPresets` / `multiRename.savePreset`), words, and the
 * one row only this sheet has, Reset all fields.
 */

import { presetKeyOf as presetKeyFor, type PresetCommands, type PresetKey } from '#lib/presets/preset-keys.js'
import type { PresetsHost, PresetsMessages } from '#lib/presets/presets-host.js'
import type { MultiRenamePreset } from '#lib/tauri-commands/index.js'
import type { MultiRenameState } from './multi-rename-state.svelte'
import { asPresetSaveRefusal } from './preset-save-refusal'
import { specsEqual } from './spec'

export type { PresetsControlApi } from '#lib/presets/preset-keys.js'

const COMMANDS: PresetCommands = {
  open: 'multiRename.openPresets',
  save: 'multiRename.savePreset',
}

/** What a keypress in the sheet means for its presets: F2 opens the menu, ⌘S saves. */
export function presetKeyOf(event: KeyboardEvent): PresetKey | null {
  return presetKeyFor(event, COMMANDS)
}

const MESSAGES: PresetsMessages = {
  title: 'multiRename.presets.title',
  edited: 'multiRename.presets.edited',
  tooltip: 'multiRename.presets.tooltip',
  saved: 'multiRename.presets.saved',
  saveAs: 'multiRename.presets.saveAs',
  rename: 'multiRename.presets.rename',
  update: 'multiRename.presets.update',
  moveUp: 'multiRename.presets.moveUp',
  moveDown: 'multiRename.presets.moveDown',
  delete: 'multiRename.presets.delete',
  name: 'multiRename.presetName',
  saveTitle: 'multiRename.presets.saveTitle',
  renameTitle: 'multiRename.presets.renameTitle',
  save: 'multiRename.presets.save',
  renameConfirm: 'multiRename.presets.renameConfirm',
  replace: 'multiRename.presets.replace',
  clash: 'multiRename.presets.clash',
  listFull: 'multiRename.presets.listFull',
}

export function multiRenamePresetsHost(tool: MultiRenameState): PresetsHost<MultiRenamePreset> {
  return {
    get presets() {
      return tool.presets
    },
    get loadedId() {
      return tool.loadedId
    },
    get edited() {
      return tool.edited
    },
    matches: (preset) => specsEqual(preset.spec, tool.spec),
    presetNamed: (name) => tool.presetNamed(name),
    load: (id) => {
      tool.loadPreset(id)
    },
    // The backend's typed refusal arrives as a thrown `PresetSaveFailure`; the control wants it answered.
    save: async (name) => {
      try {
        await tool.savePreset(name)
        return null
      } catch (e) {
        const refusal = asPresetSaveRefusal(e)
        if (refusal) return refusal
        throw e
      }
    },
    update: (id) => tool.updatePreset(id),
    rename: (args) => tool.renamePreset(args),
    move: (args) => tool.movePreset(args),
    delete: (id) => tool.deletePreset(id),
    extraRows: [
      {
        id: 'reset',
        label: 'multiRename.presets.reset',
        run: () => {
          tool.resetFields()
        },
      },
    ],
    commands: COMMANDS,
    messages: MESSAGES,
    logFeature: 'multiRename',
  }
}
