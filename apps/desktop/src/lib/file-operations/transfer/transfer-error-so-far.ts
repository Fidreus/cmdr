/** What an operation had done already when it stopped, as a sentence for its error dialog. */

import type { TransferOperationType } from '#lib/file-explorer/types.js'
import type { ProgressAtStop } from '#lib/tauri-commands/index.js'
import { formatInteger } from '#lib/intl/number-format.js'
import type { TransferTally } from '#lib/ipc/bindings.js'
import { tString } from '#lib/intl/messages.svelte.js'
import type { WriteOperationError } from '../write-operation-types'
import { w, type FriendlyErrorMessage } from './transfer-error-catalog'

/**
 * A permanent delete the OS stopped partway can't be undone, so the dialog says what's already
 * gone (ERR-RB2XQ). Nothing when nothing was, or for any other operation.
 */
export function deletedSoFar(op: TransferOperationType, progress: ProgressAtStop | null): string[] {
  // No total: it was still counting, and what's "done" is what it had counted.
  if (op !== 'delete' || progress === null || progress.filesDone === 0 || progress.filesTotal === 0) return []
  return [
    w('permissionDenied.deletedSoFar', {
      done: formatInteger(progress.filesDone),
      total: progress.filesTotal,
    }),
  ]
}

/** Whether a permanent delete was refused before it removed anything, over items it couldn't take: a selection
 *  with some is refused whole, and a lone lock when nothing had gone yet. */
export function wasRefusedWhole(
  op: TransferOperationType,
  error: WriteOperationError,
  progress: ProgressAtStop | null,
): boolean {
  if (op !== 'delete') return false
  if (error.type === 'folders_not_writable') return true
  return error.type === 'file_locked' && deletedSoFar(op, progress).length === 0
}

/** A move that stopped partway leaves what it took in its new place, whatever stopped it, so every one of its
 *  messages says how many. Nothing for a move that copies first: its originals are all still there. */
export function movedSoFar(op: TransferOperationType, progress: ProgressAtStop | null): string[] {
  const count = progress?.itemsMoved ?? 0
  return op === 'move' && count > 0 ? [w('movedSoFar', { count })] : []
}

/** The failures a move that moved nothing adds no sentence to: their own say where the originals are, or the
 *  original is what's gone. */
const SAYS_WHERE_THE_ORIGINALS_ARE: ReadonlySet<WriteOperationError['type']> = new Set([
  'destination_not_found',
  'destination_not_a_folder',
  'destination_exists',
  'destination_not_connected',
  'device_disconnected',
  'source_not_found',
  'source_not_connected',
  'source_no_longer_connected',
  'source_already_at_destination',
])

/** "Nothing has moved" under whatever stopped a move, so nobody has to wonder where their files are. Only where
 *  the backend is sure (`TransferTally.nothingMoved`), and not over numbers that say it themselves. */
export function nothingMovedYet(
  op: TransferOperationType,
  error: WriteOperationError,
  tally: TransferTally | null | undefined,
): string[] {
  if (op !== 'move' || !tally?.nothingMoved || tally.notReached < tally.total) return []
  return SAYS_WHERE_THE_ORIGINALS_ARE.has(error.type) ? [] : [w('nothingMoved')]
}

/**
 * A destination folder that went, or that a file took the place of, once some files were in it. ❗ The plain
 * sentences say nothing was written and the originals are untouched, which a move's numbers then contradict.
 * `null` for any other failure, and for one that stopped before it brought anything over.
 */
export function folderGoneMidway(
  error: WriteOperationError,
  tally: TransferTally | null | undefined,
): FriendlyErrorMessage | null {
  if (!tally || tally.done + tally.inBothPlaces + tally.notSure === 0) return null
  const family = { destination_not_found: 'destinationNotFound', destination_not_a_folder: 'destinationNotAFolder' }
  if (error.type !== 'destination_not_found' && error.type !== 'destination_not_a_folder') return null
  return {
    title: w(`${family[error.type]}.title`),
    message: w(`${family[error.type]}.suggestion`),
    suggestion: tString('fileOperations.partlyDone.hint.folderGone'),
  }
}
