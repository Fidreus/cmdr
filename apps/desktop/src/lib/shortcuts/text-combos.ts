/**
 * The combos that type or edit text, for a handler that shares its keys with a text field: bound to
 * a command, they still belong to the field while it has focus. The page-wide dispatcher asks the
 * same of a pane's commands (`routes/(main)/global-keydown.ts`).
 */

import type { CommandId } from '#lib/commands/command-ids.js'
import { getPlatform } from '#lib/platform/index.js'
import { nativeTextKeys } from '../../routes/(main)/native-text-keys'
import { isTypingKeyCombo } from './key-capture'
import { getDefaultShortcuts, getLiveShortcuts } from './shortcuts-store'

/** The commands with a text twin, whose DEFAULT keys are the OS's own editing keys. */
const TEXT_COMMANDS: readonly CommandId[] = ['edit.copy', 'edit.cut', 'edit.paste', 'edit.undo', 'selection.selectAll']

/** Whether `combo` types or edits text in a field, whatever command it's bound to. */
export function isTextCombo(combo: string): boolean {
  const { copyWithSelection, fieldOwned } = nativeTextKeys(getPlatform())
  return (
    isTypingKeyCombo(combo) ||
    copyWithSelection.has(combo) ||
    fieldOwned.has(combo) ||
    TEXT_COMMANDS.some((id) => getDefaultShortcuts(id).includes(combo))
  )
}

/**
 * Whether the key the native menu shows for `commandId` (its first live one) is a text combo, or
 * there's none. A menu fire can't say it was a key pressed in a field, so a dialog's claim on such a
 * command (`menu-claims.ts`) has to pass it on.
 */
export function menuKeyIsText(commandId: CommandId): boolean {
  const key = getLiveShortcuts(commandId).at(0)
  return key === undefined || isTextCombo(key)
}

/** Whether the native menu shows `combo` for `commandId`, so a menu fire of it can be that key. */
export function menuKeyIs(commandId: CommandId, combo: string): boolean {
  return getLiveShortcuts(commandId).at(0) === combo
}
