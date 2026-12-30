/** The operation behind the stop dialog: who it was and where it ran, for its numbers and "Copy the rest". */

import type { AdoptedOperationData, TransferProgressPropsData } from '#lib/file-explorer/pane/dialogs/dialog-props.js'
import type { NotTransferred, OperationSnapshot, TransferTally } from '#lib/ipc/bindings.js'
import { getVolumes } from '#lib/stores/volume-store.svelte.js'
import { getMainWindowOperationRows } from '../queue/main-window-operations.svelte'
import { folderNames } from '../queue/row-items'
import { folderLabel } from '../transfer/transfer-dialog-utils'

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

/** Without a volume id, only a volume's own root needs its volume's name. */
function nameOf(path: string | null, volumeId?: string): string {
  if (path === null) return ''
  const volumes = getVolumes()
  return folderLabel(volumes, path, volumeId ?? volumes.find((volume) => volume.path === path)?.id)
}

type ShownFolders = Pick<AdoptedOperationData, 'sourcePath' | 'destinationPath'>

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
  const row = rowOf(operationId)
  if (birth === null) return watchedOperation(operationId, row, shown)
  const { sourceFolderPath: sourcePath, sourceVolumeId, destVolumeId } = birth
  const destinationPath = birth.destinationPath ?? row?.destination ?? null
  return {
    operationId,
    sourcePath,
    destinationPath,
    sourceName: nameOf(sourcePath, sourceVolumeId),
    destinationName: nameOf(destinationPath, destVolumeId),
  }
}

/** ❗ The row's own paths come last: between volumes they name the volume, where the lines name the folder. */
function watchedOperation(
  operationId: string,
  row: OperationSnapshot | undefined,
  shown: ShownFolders | null,
): StoppedOperation {
  const sourcePath = shown?.sourcePath ?? row?.source ?? null
  const destinationPath = shown?.destinationPath ?? row?.destination ?? null
  // The row's items know the drive, which a path alone doesn't: "/" is the top of any server.
  const names = row === undefined ? undefined : folderNames(row)
  return {
    operationId,
    sourcePath,
    destinationPath,
    sourceName: names?.source ?? nameOf(sourcePath),
    destinationName: names?.destination ?? nameOf(destinationPath),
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
