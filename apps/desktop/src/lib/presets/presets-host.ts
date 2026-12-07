/**
 * The contract between `PresetsControl.svelte` and the dialog that hosts it: the host's preset
 * list and its calls (each a plain async function over its own state and IPC), whether the
 * current settings match a preset, its two registry commands, and its message keys. Everything
 * else (the menu, "(edited)", the name popover, the clash and list-full asks, the F2 echo) is the
 * control's, so presets behave the same in every dialog.
 */

import type { MessageKey } from '#lib/intl/keys.gen.js'
import type { PresetCommands } from './preset-keys'
import type { PresetDirection, PresetLike } from './preset-menu'

/** Why a save didn't change the list: both backends answer this same shape. */
export type PresetSaveRefusal = { type: 'listFull'; max: number }

/** A row the host adds above Save as preset… (Multi-rename's Reset all fields). */
export interface PresetsExtraRow {
  /** Unique among the menu's rows; also the row's `data-menu-row` value. */
  id: string
  label: MessageKey
  run: () => void
}

/**
 * The words, as the host's own keys, so each keeps the translator context of its dialog. The
 * English copy is the same everywhere; a host's keys only say where the words show.
 */
export interface PresetsMessages {
  /** The button's label and the menu's accessible name. */
  title: MessageKey
  /** `{preset} (edited)` on the button. */
  edited: MessageKey
  tooltip: MessageKey
  saved: MessageKey
  saveAs: MessageKey
  rename: MessageKey
  update: MessageKey
  moveUp: MessageKey
  moveDown: MessageKey
  delete: MessageKey
  /** The name field's label. */
  name: MessageKey
  saveTitle: MessageKey
  renameTitle: MessageKey
  save: MessageKey
  renameConfirm: MessageKey
  replace: MessageKey
  /** `{preset}`: the other preset's name. */
  clash: MessageKey
  /** `{max}`: how many presets Cmdr keeps. */
  listFull: MessageKey
}

export interface PresetsHost<P extends PresetLike> {
  /** Top to bottom: the menu numbers them by place. */
  readonly presets: readonly P[]
  /** The preset the settings came from, or `null`. */
  readonly loadedId: string | null
  /** The settings no longer match the loaded preset: the button says "(edited)". */
  readonly edited: boolean
  /**
   * Whether `preset` already holds the current settings, so its Update would change nothing. Method
   * syntax on purpose: it keeps a `PresetsHost<SyncPreset>` assignable where `mount` can't infer `P`.
   */
  matches(preset: P): boolean
  /** The saved preset the backend would treat as `name` (trimmed, any case), if any. */
  presetNamed: (name: string) => P | undefined
  load: (id: string) => void | Promise<void>
  /** Saves the settings under `name` (over the preset with that name); a full list refuses. */
  save: (name: string) => Promise<PresetSaveRefusal | null>
  update: (id: string) => Promise<void>
  rename: (args: { id: string; name: string }) => Promise<void>
  move: (args: { id: string; direction: PresetDirection }) => Promise<void>
  delete: (id: string) => Promise<void>
  /** The host's own rows above Save as preset…. */
  readonly extraRows?: readonly PresetsExtraRow[]
  readonly commands: PresetCommands
  readonly messages: PresetsMessages
  /** The logger feature a failed call is logged under (`multiRename`, `sync`). */
  readonly logFeature: string
}
