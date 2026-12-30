/** The operation behind the stop dialog: who it was and where it ran, for its numbers and "Copy the rest". */

import type { AdoptedOperationData, TransferProgressPropsData } from '#lib/file-explorer/pane/dialogs/dialog-props.js'
import type { NotTransferred, TransferTally } from '#lib/ipc/bindings.js'
import { getVolumes } from '#lib/stores/volume-store.svelte.js'
import { getMainWindowOperationRows } from '../queue/main-window-operations.svelte'
import { folderNames } from '../queue/row-items'
import { deriveTransferLabel } from '../transfer/transfer-dialog-utils'

export interface StoppedOperation {
  operationId: string
  sourcePath: string | null
  destinationPath: string | null
  sourceName: string
  destinationName: string
}

function rowOf(operationId: string) {
  return getMainWindowOperationRows().find(({ snapshot }) => snapshot.operationId === operationId)?.snapshot
}

/** How a line names the folder at `path`. Without a volume id, only a volume's own root needs its volume's name. */
function folderLabel(path: string | null, volumeId: string | undefined): string {
  if (path === null) return ''
  const volume = getVolumes().find(({ id, path: root }) => (volumeId === undefined ? root === path : id === volumeId))
  return deriveTransferLabel(path, volume?.path ?? '/', volume?.name ?? '')
}

type ShownFolders = Pick<AdoptedOperationData, 'sourcePath' | 'destinationPath'>

/** ❗ The queue row comes last: between volumes it names the volume, where the lines name the folder. */
function foldersOf(operationId: string, birth: TransferProgressPropsData | null, shown: ShownFolders | null) {
  const row = rowOf(operationId)
  return {
    sourcePath: birth?.sourceFolderPath ?? shown?.sourcePath ?? row?.source ?? null,
    destinationPath: birth?.destinationPath ?? shown?.destinationPath ?? row?.destination ?? null,
  }
}

/**
 * `birth` is what this window started it with, `shown` what its progress dialog showed when the window only
 * watched it.
 */
export function stoppedOperation(
  operationId: string | null,
  birth: TransferProgressPropsData | null,
  shown: ShownFolders | null = null,
): StoppedOperation | null {
  if (operationId === null) return null
  const { sourcePath, destinationPath } = foldersOf(operationId, birth, shown)
  const row = birth === null ? rowOf(operationId) : undefined
  // The queue's row knows which drive a path is on, which the paths alone don't: "/" is the top of any server.
  const known = row && folderNames(row)
  return {
    operationId,
    sourcePath,
    destinationPath,
    sourceName: known?.source ?? folderLabel(sourcePath, birth?.sourceVolumeId),
    destinationName: known?.destination ?? folderLabel(destinationPath, birth?.destVolumeId),
  }
}

/** What the stopped operation left behind, off its kept row, which lands a moment after the stop: without the items. */
export function keptList(operationId: string | null): NotTransferred | null {
  return operationId === null ? null : (rowOf(operationId)?.notTransferred ?? null)
}

/** The stopped operation's numbers off its kept row, for a view that heard no `write-error` of its own. */
export function keptTally(operationId: string | null): TransferTally | null {
  return keptList(operationId)?.tally ?? null
}

/** Whether the queue kept the stopped operation's row and says it can't start again. */
export function keptWithoutRetry(operationId: string | null): boolean {
  if (operationId === null) return true
  const row = rowOf(operationId)
  return row?.status === 'failed' && !row.canRetry
}
