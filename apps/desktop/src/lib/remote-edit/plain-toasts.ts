/** The toasts that are a sentence and nothing else, so the action modules can say them without a cycle. */
import type { PutBackRefusal, RemoteEdit, RemoteEditActionError } from '#lib/ipc/bindings.js'
import { addToast } from '#lib/ui/toast/index.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { joinSentences } from '#lib/intl/sentence-join.js'
import { putBackRefusalWords } from './edit-words'
import { placeKey } from './place-words'

/** Long enough for a two-sentence notice. */
export const NOTICE_TIMEOUT_MS = 8000

export function sayPutBackDone({ fileName, place }: Pick<RemoteEdit, 'fileName' | 'place'>): void {
  addToast(tString(placeKey('remoteEdit.toast.putBackDone', place), { fileName }), { level: 'success' })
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

/** “Show files being edited” with nothing to show. */
export function sayNothingEdited(): void {
  addToast(tString('remoteEdit.toast.nothing'), { level: 'info', id: 'remote-edit-nothing' })
}
