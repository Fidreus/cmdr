/**
 * What the list, the dialogs, and the toasts do about a file being edited. Fire-and-forget: the
 * next list says how it went, and a refusal is a toast. Nothing here throws.
 */

import {
  acceptRemoteEditPlace,
  compareRemoteEdit,
  resolveRemoteEditConflict,
  saveRemoteEditAsCopy,
  setRemoteEditAutoUpload,
  showRemoteEditOrphan,
  stopRemoteEdit,
  trashRemoteEditOrphan,
  uploadRemoteEditNow,
} from '#lib/tauri-commands/index.js'
import type { RemoteEdit, RemoteEditConflictAnswer, RemoteEditStop } from '#lib/ipc/bindings.js'
import { openCompareWindow } from '#lib/file-compare/open-compare.js'
import { revealPathInBestPane } from '#lib/file-explorer/navigation/navigate-and-select.js'
import { focusHome } from '#lib/ui/focus-restore.js'
import { getAppLogger } from '#lib/logging/logger.js'
import type { ExplorerAPI } from '../../routes/(main)/explorer-api'
import type { EditAction } from './edit-words'
import type { EditWish } from './edit-news'
import { asActionFailure } from './failures'
import { filesAreGone, sayActionRefused, sayAskingAgain } from './plain-toasts'
import { askPutBack } from './put-back.svelte'
import { closeRemoteEditList, leaveListFor, remoteEditState } from './remote-edit-state.svelte'
import { dropWish, wishFor } from './wishes'

const log = getAppLogger('remote-edit')

let getExplorer: () => ExplorerAPI | undefined = () => undefined

/** The host hands over how to reach the panes, for “Show in pane”. */
export function setRemoteEditExplorer(next: () => ExplorerAPI | undefined): void {
  getExplorer = next
}

async function run(command: () => Promise<void>, onRefused?: () => void): Promise<void> {
  try {
    await command()
  } catch (error) {
    onRefused?.()
    const why = asActionFailure(error)
    if (why === null) log.warn('A command about an edited file got no answer: {error}', { error })
    else sayActionRefused(why)
  }
}

/** Runs a command whose end a later list shows (`wishes.ts`). */
async function runFor(sessionId: string, wish: EditWish, command: () => Promise<void>): Promise<void> {
  wishFor(sessionId, wish)
  await run(command, () => {
    dropWish(sessionId)
  })
}

export function uploadNow(sessionId: string): Promise<void> {
  return run(() => uploadRemoteEditNow(sessionId))
}

/** `place` is what the person was shown, ❌ never one read later. */
export function acceptPlace(sessionId: string, place: number): Promise<void> {
  return run(() => acceptRemoteEditPlace(sessionId, place))
}

export function setAutoUpload(sessionId: string, enabled: boolean): Promise<void> {
  return run(() => setRemoteEditAutoUpload(sessionId, enabled))
}

export function closeEditDialog(): void {
  remoteEditState.dialog = null
}

/** `conflict` is the id of the version the person was shown, ❌ never one read at press time. */
export function answerConflict(edit: RemoteEdit, conflict: number, answer: RemoteEditConflictAnswer): Promise<void> {
  closeEditDialog()
  const { sessionId, fileName } = edit
  const command = (): Promise<void> => resolveRemoteEditConflict(sessionId, conflict, answer)
  switch (answer) {
    case 'saveMineAsCopy':
      return runFor(sessionId, { type: 'saveCopy', fileName }, command)
    case 'useServers':
      return runFor(sessionId, { type: 'useServers' }, command)
    case 'replaceServers':
      return edit.status.type === 'conflict' && edit.status.about === 'putBack'
        ? runFor(sessionId, { type: 'putBack' }, command)
        : run(command)
    case 'dropPutBack':
      return run(command)
  }
}

/** Both files have the same name, so each side says whose version it is. */
export async function compareVersions({ sessionId, place }: Pick<RemoteEdit, 'sessionId' | 'place'>): Promise<void> {
  await run(async () => {
    const { mine, server } = await compareRemoteEdit(sessionId)
    await openCompareWindow({ ...mine, version: 'mine' }, { ...server, version: place })
  })
}

/** Stops for good. `trashEdit` only on the person's own word: a newer save may have come since. */
export function stopEditing(edit: RemoteEdit, how: RemoteEditStop): Promise<void> {
  closeEditDialog()
  // The upload on the way out may be the file's first, and the last list is gone before it says so.
  const uploadsOnTheWay = how === 'uploadFirst' && edit.hasUnsent && edit.original === 'kept'
  const offersPutBack = edit.canPutBack || uploadsOnTheWay
  const wish: EditWish = { type: 'stop', trashed: how === 'trashEdit', offersPutBack }
  return runFor(edit.sessionId, wish, () => stopRemoteEdit(edit.sessionId, how))
}

/** Asks where the server lacks something, else stops. `uploadFirst` even then: a save can land in between. */
function askToStop(edit: RemoteEdit): void {
  if (edit.hasUnsent) remoteEditState.dialog = { kind: 'stop', sessionId: edit.sessionId }
  else void stopEditing(edit, 'uploadFirst')
}

/** Nothing was edited yet, so there's nothing to say about it either. */
export function cancelOpening(sessionId: string): Promise<void> {
  return run(() => stopRemoteEdit(sessionId, 'trashEdit'))
}

export async function showInPane(edit: Pick<RemoteEdit, 'path'>): Promise<void> {
  const explorer = getExplorer()
  if (explorer === undefined) return
  await revealPathInBestPane(explorer, { path: edit.path, kind: 'file' })
  focusHome()
}

/** A row's button. Those that open a dialog or a pane close the list, which would cover it. */
export function runEditAction(action: EditAction, edit: RemoteEdit): void {
  switch (action) {
    case 'uploadNow':
      // Its row goes on saying that it waits, so this is all the person hears of the press.
      if (edit.status.type === 'waiting') sayAskingAgain(edit)
      void uploadNow(edit.sessionId)
      return
    case 'tryAgain':
      void uploadNow(edit.sessionId)
      return
    case 'acceptPlace':
      // What the row showed as it was pressed, so a yes never means a place that answers since.
      if (edit.status.type === 'unrecognized') void acceptPlace(edit.sessionId, edit.status.place)
      return
    case 'saveAsNew':
      void runFor(edit.sessionId, { type: 'saveNew', fileName: edit.fileName }, () =>
        saveRemoteEditAsCopy(edit.sessionId),
      )
      return
    case 'cancelOpening':
      void cancelOpening(edit.sessionId)
      return
    case 'resolve':
      leaveListFor(edit.sessionId)
      remoteEditState.dialog = { kind: 'conflict', sessionId: edit.sessionId }
      return
    case 'putBack':
      leaveListFor(edit.sessionId)
      askPutBack({ type: 'session', sessionId: edit.sessionId })
      return
    case 'show':
      closeRemoteEditList()
      void showInPane(edit)
      return
    case 'stop':
      if (edit.hasUnsent) leaveListFor(edit.sessionId)
      askToStop(edit)
  }
}

export function showOrphan(orphanId: string): Promise<void> {
  return run(() => showRemoteEditOrphan(orphanId))
}

export function trashOrphan(orphanId: string): Promise<void> {
  return run(async () => {
    await trashRemoteEditOrphan(orphanId)
    filesAreGone()
  })
}
