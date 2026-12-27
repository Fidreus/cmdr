/** The toasts that are a sentence and nothing else, so the action modules can say them without a cycle. */
import type { PutBackRefusal, RemoteEdit, RemoteEditActionError } from '#lib/ipc/bindings.js'
import { addToast } from '#lib/ui/toast/index.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { joinSentences } from '#lib/intl/sentence-join.js'
import { putBackRefusalWords, serverParams } from './edit-words'
import { placeKey } from './place-words'
import { remoteEditState, serverNameOf } from './remote-edit-state.svelte'

/** Long enough for a two-sentence notice. */
export const NOTICE_TIMEOUT_MS = 8000

/**
 * For a working copy that was replaced: not every app notices, and a save of what it still shows would
 * send the old version back.
 */
export function withReopenAdvice(message: string): string {
  return joinSentences([message, tString('remoteEdit.toast.reopenInApp')])
}

export function sayPutBackDone({ fileName, place }: Pick<RemoteEdit, 'fileName' | 'place'>): void {
  const message = tString(placeKey('remoteEdit.toast.putBackDone', place), { fileName })
  // Once editing stopped, there's no copy left to open.
  const isEdited = remoteEditState.sessions.some((edit) => edit.fileName === fileName && edit.place === place)
  if (isEdited) addToast(withReopenAdvice(message), { level: 'success', timeoutMs: NOTICE_TIMEOUT_MS })
  else addToast(message, { level: 'success' })
}

export function sayPutBackRefused(why: PutBackRefusal): void {
  addToast(joinSentences([`${tString('remoteEdit.putBack.refusedTitle')}.`, putBackRefusalWords(why)]), {
    level: 'warn',
    timeoutMs: NOTICE_TIMEOUT_MS,
  })
}

export function sayActionRefused(why: RemoteEditActionError): void {
  const key = why.type === 'sessionOver' ? 'remoteEdit.toast.sessionOver' : 'remoteEdit.toast.filesStayed'
  addToast(tString(key), { level: why.type === 'sessionOver' ? 'info' : 'warn', id: `remote-edit-${why.type}` })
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
