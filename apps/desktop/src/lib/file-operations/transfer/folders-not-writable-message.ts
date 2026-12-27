/**
 * What a permanent delete that can't remove everything says: the delete dialog up front, and the error
 * dialog for a start that skipped it. Backend: `crates/cmdr-operations/src/delete/unwritable_folders.rs`.
 */
import { formatInteger } from '#lib/intl/number-format.js'
import { joinSentences } from '#lib/intl/sentence-join.js'
import { lastName } from '#lib/path/grammar.js'
import { escapeHtml } from '#lib/tooltip/tooltip.js'
import { w, type FriendlyErrorMessage } from './transfer-error-catalog'

/** Selected items a permanent delete can't remove whole, by why. */
export interface UnwritableSelection {
  /** One of them, whose name the message uses when it's the only item selected. */
  path: string
  /** How many items are selected. */
  itemCount: number
  ownedByAnotherUser: number
  readOnly: number
}

/** Why a permanent delete doesn't start: folders in the selection take no changes from us. `stopped`: one
 *  that did start was refused, so it also says nothing went. */
export function foldersNotWritableMessage(
  selection: UnwritableSelection,
  { stopped = false }: { stopped?: boolean } = {},
): FriendlyErrorMessage {
  const { title, message, suggestion } = reasonFor(selection)
  if (!stopped) return { title, message, suggestion }
  return { title, message: joinSentences([message, w('foldersNotWritable.message.nothingDeleted')]), suggestion }
}

function reasonFor(selection: UnwritableSelection): FriendlyErrorMessage {
  const { path, itemCount, ownedByAnotherUser, readOnly } = selection
  // Turning on write access alone wouldn't get past another user's folder, so that one leads.
  const reason = ownedByAnotherUser > 0 ? 'ownedByAnotherUser' : 'readOnly'
  const suggestion = w(`foldersNotWritable.suggestion.${reason}`)
  if (itemCount === 1) {
    const name = lastName(path)
    return {
      title: w('foldersNotWritable.title.one', { name }),
      message: w(`foldersNotWritable.message.${reason}One`, { name: escapeHtml(name) }),
      suggestion,
    }
  }
  const blockedText = formatInteger(ownedByAnotherUser + readOnly)
  const sentences = [
    ownedByAnotherUser > 0
      ? w('foldersNotWritable.message.ownedByAnotherUserSome', { count: ownedByAnotherUser })
      : null,
    readOnly > 0 ? w('foldersNotWritable.message.readOnlySome', { count: readOnly }) : null,
  ]
  return {
    title: w('foldersNotWritable.title.some', { blockedText, totalText: formatInteger(itemCount) }),
    message: joinSentences(sentences.filter((sentence) => sentence !== null)),
    suggestion,
  }
}
