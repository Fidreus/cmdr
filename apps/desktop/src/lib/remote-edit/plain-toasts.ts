/** The toasts that are a sentence and nothing else, so the action modules can say them without a cycle. */
import type { PutBackRefusal, RemoteEdit, RemoteEditActionError } from '#lib/ipc/bindings.js'
import { addToast } from '#lib/ui/toast/index.js'
import { nextStepToast, retireNextStepToast } from '#lib/ui/toast/next-step-toast.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { joinSentences } from '#lib/intl/sentence-join.js'
import { putBackRefusalNamesNextStep, putBackRefusalWords, serverParams } from './edit-words'
import { placeKey } from './place-words'
import { remoteEditState, serverNameOf } from './remote-edit-state.svelte'

/** Long enough for a two-sentence notice. */
export const NOTICE_TIMEOUT_MS = 8000

const PUT_BACK_REFUSED_TOAST_ID = 'remote-edit-put-back-refused'
const FILES_STAYED_TOAST_ID = 'remote-edit-filesStayed'

/**
 * For a working copy that was replaced: not every app notices, and a save of what it still shows would
 * send the old version back.
 */
export function withReopenAdvice(message: string): string {
  return joinSentences([message, tString('remoteEdit.toast.reopenInApp')])
}

export function sayPutBackDone({ fileName, place }: Pick<RemoteEdit, 'fileName' | 'place'>): void {
  retireNextStepToast(PUT_BACK_REFUSED_TOAST_ID)
  const message = tString(placeKey('remoteEdit.toast.putBackDone', place), { fileName })
  // Once editing stopped, there's no copy left to open.
  const isEdited = remoteEditState.sessions.some((edit) => edit.fileName === fileName && edit.place === place)
  if (isEdited) {
    addToast(withReopenAdvice(message), { level: 'success', ...nextStepToast(`remote-edit-put-back:${fileName}`) })
  } else addToast(message, { level: 'success' })
}

export function sayPutBackRefused(why: PutBackRefusal): void {
  addToast(joinSentences([`${tString('remoteEdit.putBack.refusedTitle')}.`, putBackRefusalWords(why)]), {
    level: 'warn',
    ...(putBackRefusalNamesNextStep(why)
      ? nextStepToast(PUT_BACK_REFUSED_TOAST_ID)
      : { id: PUT_BACK_REFUSED_TOAST_ID, timeoutMs: NOTICE_TIMEOUT_MS }),
  })
}

export function sayActionRefused(why: RemoteEditActionError): void {
  if (why.type === 'sessionOver') {
    addToast(tString('remoteEdit.toast.sessionOver'), { level: 'info', id: 'remote-edit-sessionOver' })
  } else {
    addToast(tString('remoteEdit.toast.filesStayed'), { level: 'warn', ...nextStepToast(FILES_STAYED_TOAST_ID) })
  }
}

/** The files did go this time. */
export function filesAreGone(): void {
  retireNextStepToast(FILES_STAYED_TOAST_ID)
}

/** “Upload now” on a file whose server is away: Cmdr asks once more, and goes on waiting if nobody answers. */
export function sayAskingAgain(edit: Pick<RemoteEdit, 'volumeId' | 'serverName' | 'place'>): void {
  const words = tString(placeKey('remoteEdit.toast.askingAgain', edit.place), serverParams(serverNameOf(edit)))
  addToast(words, { level: 'info', id: 'remote-edit-asking-again' })
}

/** “Show files being edited” with nothing to show. */
export function sayNothingEdited(): void {
  addToast(tString('remoteEdit.toast.nothing'), { level: 'info', id: 'remote-edit-nothing' })
}
