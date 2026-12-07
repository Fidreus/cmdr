/**
 * The preset keys every Presets control shares: F2 opens the Presets menu (Total Commander's key
 * for it) and ⌘S saves the current settings as a preset. Each host names its own two registry
 * commands (`multiRename.openPresets`, `synchronizeFolders.savePreset`, …), so this asks the
 * registry rather than testing key flags.
 */

import type { CommandId } from '#lib/commands/command-ids.js'
import { eventMatchesCommand } from '#lib/shortcuts/index.js'

/** A host's two preset commands: the one that opens the menu (F2) and the one that saves (⌘S). */
export interface PresetCommands {
  open: CommandId
  save: CommandId
}

/** What a keypress means for the presets, if anything. */
export type PresetKey = 'openMenu' | 'save'

export function presetKeyOf(event: KeyboardEvent, commands: PresetCommands): PresetKey | null {
  // A key that finishes an IME composition belongs to the field, never to the dialog.
  if (event.isComposing) return null
  if (eventMatchesCommand(event, commands.open)) return 'openMenu'
  if (eventMatchesCommand(event, commands.save)) return 'save'
  return null
}

/** The two roads one F2 can arrive by: the dialog's keydown, and File > Rename's accelerator. */
export type KeyRoad = 'keyboard' | 'menu'

/**
 * What a `bind:this` ref to `PresetsControl` exposes: the host dialog routes F2 and ⌘S to it. A
 * typed ref, since the type-aware linter can't see a component's exports.
 */
export interface PresetsControlApi {
  /** F2 from either road: toggles the Presets menu once per press. */
  pressOpenKey: (road: KeyRoad) => void
  /** ⌘S: the name popover, to save the current settings as a preset. */
  openSave: () => void
}

/**
 * The two fires of one keypress land milliseconds apart; a person can't press the key and
 * pick the menu item inside this. Same window as the dispatch core's (`dispatch-dedup.ts`).
 */
const ECHO_WINDOW_MS = 300

/**
 * Tells the second half of a keyboard + menu double fire from a real press: the OTHER
 * road within the window is the echo, while a second press on the same road (a quick
 * double tap, key repeat) always counts. An echo doesn't extend the window. F2 toggles
 * the menu, so an echo let through would close what the first half opened.
 */
export function createKeyRoadEcho(now: () => number = Date.now): (road: KeyRoad) => boolean {
  let last: { road: KeyRoad; at: number } | null = null
  return (road) => {
    const at = now()
    if (last !== null && last.road !== road && at - last.at < ECHO_WINDOW_MS) return true
    last = { road, at }
    return false
  }
}
