/**
 * What this build's own registries say about the values in a settings file: the same checks a change
 * in Settings goes through. ❗ A verdict can only take a value out of the import; which settings may
 * come from a file at all is the backend's list (`src-tauri/src/settings_file/sorting.rs`).
 */

import type { CheckedFileValue, FileSetting, FileShortcut, FileValueVerdict } from '#lib/tauri-commands/index.js'
import { commands, commandOffered } from '#lib/commands/command-registry.js'
import { getPlatform } from '#lib/platform/index.js'
import { getSetting, SettingValidationError } from '#lib/settings/settings-store.js'
import { getSettingDefinition, validateSettingWrite } from '#lib/settings/settings-registry.js'
import type { SettingId } from '#lib/settings/types.js'
import {
  getEffectiveShortcuts,
  isFixedKeyCommand,
  isNativeShortcutCommand,
  toCanonicalShortcut,
  typingRefusal,
} from '#lib/shortcuts/index.js'

/** Same content: an array setting arrives as a fresh array every time. */
function isSame(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b)
}

function settingVerdict({ id, value }: FileSetting): FileValueVerdict {
  // The registry's own map, never a plain object: `__proto__` and friends find nothing.
  if (getSettingDefinition(id) === undefined) return 'invalid'
  try {
    validateSettingWrite(id, value)
  } catch (error) {
    if (error instanceof SettingValidationError) return 'invalid'
    throw error
  }
  return isSame(getSetting(id as SettingId), value) ? 'same' : 'changes'
}

const MAC_MODIFIERS = /[⌘⌃⌥⇧]/u
const WORD_MODIFIERS = /(?:Ctrl|Alt|Shift|Super|Win)\+/u
/** What's left once the modifiers are off: one character, an arrow, or a key's name (`F5`, `PageUp`). */
const KEY = /^(?:[^\s⌘⌃⌥⇧]|F\d{1,2}|[A-Z][A-Za-z]{1,15})$/u

/** Whether a keypress here could ever produce `combo`, spelled the way one does. */
function isComboHere(combo: string): boolean {
  if (combo === '' || toCanonicalShortcut(combo) !== combo) return false
  if (getPlatform() === 'macos') {
    return !WORD_MODIFIERS.test(combo) && KEY.test(combo.replace(/^⌘?⌃?⌥?⇧?(?=.)/u, ''))
  }
  return (
    !MAC_MODIFIERS.test(combo) && KEY.test(combo.replace(/^(?:Ctrl\+)?(?:Alt\+)?(?:Shift\+)?(?:Super\+)?(?=.)/u, ''))
  )
}

function shortcutVerdict({ commandId, keys }: FileShortcut): FileValueVerdict {
  const command = commands.find((candidate) => candidate.id === commandId)
  if (command === undefined || !commandOffered(command)) return 'invalid'
  if (isNativeShortcutCommand(commandId) || isFixedKeyCommand(commandId)) return 'invalid'
  // An empty list is a choice: this command has no key.
  const fits = keys.every((combo) => isComboHere(combo) && typingRefusal(combo, command.scope) === null)
  if (!fits || new Set(keys).size !== keys.length) return 'invalid'
  return isSame(getEffectiveShortcuts(commandId), keys) ? 'same' : 'changes'
}

export function judgeSettings(settings: FileSetting[]): CheckedFileValue[] {
  return settings.map((setting) => ({ id: setting.id, verdict: settingVerdict(setting) }))
}

export function judgeShortcuts(shortcuts: FileShortcut[]): CheckedFileValue[] {
  return shortcuts.map((shortcut) => ({ id: shortcut.commandId, verdict: shortcutVerdict(shortcut) }))
}
