/** Says what `edit-news.ts` found, and how an opening went. Which toast, its level, and its buttons. */

import type { RemoteEdit, RemoteEditOpenEnded, RemoteEditOrphan } from '#lib/ipc/bindings.js'
import { addToast, dismissToast } from '#lib/ui/toast/index.js'
import { nextStepToast, retireNextStepToast } from '#lib/ui/toast/next-step-toast.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { formatInteger } from '#lib/intl/number-format.js'
import { getSetting } from '#lib/settings/index.js'
import { OpenPathFailure } from '#lib/tauri-commands/index.js'
import { explainEditorRefusal, reportEditorOpened } from '#lib/text-editor/open-file-in-editor.js'
import { explainCopyRefusal } from '#lib/file-explorer/pane/opening/default-app-open.js'
import { needsAnswer, type EditNews } from './edit-news'
import { notOpenedNamesNextStep, notOpenedWords, serverParams } from './edit-words'
import OpeningManyToastContent from './OpeningManyToastContent.svelte'
import { placeKey } from './place-words'
import OpeningToastContent from './OpeningToastContent.svelte'
import RemoteEditToastContent from './RemoteEditToastContent.svelte'
import { NOTICE_TIMEOUT_MS, sayPutBackDone, withReopenAdvice } from './plain-toasts'
import { askPutBack } from './put-back.svelte'
import { showOrphan, trashOrphan } from './remote-edit-actions'
import { editAt, openRemoteEditList, serverNameOf } from './remote-edit-state.svelte'

export interface EditToastAction {
  label: string
  run: () => void
  primary?: boolean
}

const KEPT_TOAST_ID = 'remote-edit-kept'
const ORPHAN_TOAST_ID = 'remote-edit-orphan'
const OPENING_MANY_TOAST_ID = 'remote-edit-opening-many'
const openingToastId = (sessionId: string): string => `remote-edit-opening:${sessionId}`
/** One per file, so what happens to it next replaces what was said about it before. */
const fileToastId = ({ sessionId }: RemoteEdit): string => `remote-edit:${sessionId}`

function showAction(edit: RemoteEdit | null): EditToastAction {
  return {
    label: tString('remoteEdit.toast.show'),
    primary: true,
    run: () => {
      openRemoteEditList(edit?.sessionId ?? null)
    },
  }
}

function about(edit: RemoteEdit): { fileName: string; hasServer: 'yes' | 'no'; server: string } {
  return { fileName: edit.fileName, ...serverParams(serverNameOf(edit)) }
}

/** F4 on a file nobody was editing: what will happen to each save. */
function sayStarted({ volumeId, path, fileName, place }: RemoteEditOpenEnded): void {
  const edit = editAt(volumeId, path)
  const automatic = edit?.autoUpload ?? getSetting('remoteEdits.uploadOnSave')
  const server = serverNameOf(edit ?? { volumeId, place, serverName: null })
  addToast(
    tString(placeKey(automatic ? 'remoteEdit.toast.started' : 'remoteEdit.toast.startedManual', place), {
      fileName,
      ...serverParams(server),
    }),
    { level: 'info', timeoutMs: NOTICE_TIMEOUT_MS, id: edit === undefined ? undefined : fileToastId(edit) },
  )
}

/** A download that takes a moment: progress and Cancel, until it ends. */
export function sayOpening(edit: RemoteEdit): void {
  addToast(OpeningToastContent, {
    id: openingToastId(edit.sessionId),
    level: 'info',
    dismissal: 'persistent',
    props: { edit },
  })
}

export function openingIsOver(sessionId: string): void {
  dismissToast(openingToastId(sessionId))
}

/** Several downloads at once: one toast for all, or they'd fill the corner. */
export function sayOpeningMany(): void {
  addToast(OpeningManyToastContent, { id: OPENING_MANY_TOAST_ID, level: 'info', dismissal: 'persistent' })
}

export function openingManyIsOver(): void {
  dismissToast(OPENING_MANY_TOAST_ID)
}

/** `alreadyEdited`: F4 on a file that's being edited brings its app up again, which says enough. */
export function sayOpenEnded(ended: RemoteEditOpenEnded, { alreadyEdited }: { alreadyEdited: boolean }): void {
  const { outcome, fileName, path, volumeId } = ended
  const refusedToastId = `remote-edit-not-opened:${path}`
  if (outcome.type !== 'notOpened') retireNextStepToast(refusedToastId)
  switch (outcome.type) {
    case 'openedInEditor':
      reportEditorOpened(outcome.report)
      if (!alreadyEdited) sayStarted(ended)
      return
    // The app coming up is the answer. The person may only want to read; a first save says the rest.
    case 'opened':
      return
    case 'notOpened':
      switch (outcome.why.type) {
        case 'editor':
          void explainEditorRefusal(path, outcome.why.error, { volumeId })
          return
        case 'app':
          void explainCopyRefusal(volumeId, { path, name: fileName }, new OpenPathFailure(outcome.why.error))
          return
        default:
          addToast(notOpenedWords(outcome.why, ended), {
            level: 'warn',
            ...(notOpenedNamesNextStep(outcome.why)
              ? nextStepToast(refusedToastId)
              : { id: refusedToastId, timeoutMs: NOTICE_TIMEOUT_MS }),
          })
      }
  }
}

function sayFirstSave(edit: RemoteEdit): void {
  addToast(RemoteEditToastContent, {
    id: fileToastId(edit),
    level: 'info',
    timeoutMs: NOTICE_TIMEOUT_MS,
    props: {
      message: tString(
        placeKey(edit.autoUpload ? 'remoteEdit.toast.firstSave' : 'remoteEdit.toast.firstSaveManual', edit.place),
        about(edit),
      ),
      actions: [showAction(edit)],
    },
  })
}

function sayStopped({ edit, trashed, offersPutBack }: Extract<EditNews, { type: 'stopped' }>): void {
  const message = tString(
    placeKey(trashed ? 'remoteEdit.toast.stoppedTrashed' : 'remoteEdit.toast.stopped', edit.place),
    {
      fileName: edit.fileName,
    },
  )
  if (!offersPutBack) {
    addToast(message, { id: fileToastId(edit), level: 'info' })
    return
  }
  addToast(RemoteEditToastContent, {
    id: fileToastId(edit),
    level: 'info',
    timeoutMs: NOTICE_TIMEOUT_MS,
    props: {
      message,
      actions: [
        {
          label: tString('remoteEdit.action.putBack'),
          run: () => {
            askPutBack({ type: 'session', sessionId: edit.sessionId })
          },
        },
      ],
    },
  })
}

/** Saves the last run left. It stays: the person may be the only one who knows they matter. */
function sayKept(edits: RemoteEdit[]): void {
  const [first] = edits
  addToast(RemoteEditToastContent, {
    id: KEPT_TOAST_ID,
    level: 'warn',
    dismissal: 'persistent',
    props: {
      message:
        edits.length === 1
          ? tString('remoteEdit.toast.keptOne', about(first))
          : tString('remoteEdit.toast.keptMany', { count: edits.length, countText: formatInteger(edits.length) }),
      actions: [showAction(first)],
    },
  })
}

/** Says one piece of news. A `problem` is for the screen reader: the corner item shows it, and no toast does. */
export function sayNews(news: EditNews): void {
  switch (news.type) {
    case 'firstSave':
      sayFirstSave(news.edit)
      return
    case 'stopped':
      sayStopped(news)
      return
    case 'savedAsNew':
      addToast(
        news.wish.type === 'saveCopy'
          ? tString(placeKey('remoteEdit.toast.copySaved', news.edit.place), {
              copyName: news.edit.fileName,
              fileName: news.wish.fileName,
            })
          : tString(placeKey('remoteEdit.toast.newFileSaved', news.edit.place), { copyName: news.edit.fileName }),
        { id: fileToastId(news.edit), level: 'success', timeoutMs: NOTICE_TIMEOUT_MS },
      )
      return
    case 'usingServers':
      addToast(
        withReopenAdvice(
          tString(placeKey('remoteEdit.toast.usingServers', news.edit.place), { fileName: news.edit.fileName }),
        ),
        { level: 'success', ...nextStepToast(fileToastId(news.edit)) },
      )
      return
    case 'putBackDone':
      sayPutBackDone(news.edit)
      return
    case 'kept':
      sayKept(news.edits)
      return
    case 'problem':
      // “Each save goes back to the server” isn't so any more, and it would cover the question.
      if (needsAnswer(news.edit)) dismissToast(fileToastId(news.edit))
      return
  }
}

/** The kept edits' toast has nothing left to point at. */
export function keptAreGone(): void {
  dismissToast(KEPT_TOAST_ID)
}

/**
 * Leftovers of an earlier run, one at a time: they never go by themselves, and a stack full of
 * lasting toasts drops new ones. The next shows once this one is dealt with.
 */
export function syncOrphanToast(orphans: readonly RemoteEditOrphan[]): void {
  if (orphans.length === 0) {
    dismissToast(ORPHAN_TOAST_ID)
    return
  }
  const { orphanId, fileName, fileCount } = orphans[0]
  addToast(RemoteEditToastContent, {
    id: ORPHAN_TOAST_ID,
    level: 'warn',
    dismissal: 'persistent',
    props: {
      message: tString('remoteEdit.orphan.message', {
        fileName,
        count: fileCount,
        countText: formatInteger(fileCount),
      }),
      actions: [
        { label: tString('remoteEdit.orphan.trash'), run: () => void trashOrphan(orphanId) },
        { label: tString('remoteEdit.orphan.show'), primary: true, run: () => void showOrphan(orphanId) },
      ],
    },
  })
}
