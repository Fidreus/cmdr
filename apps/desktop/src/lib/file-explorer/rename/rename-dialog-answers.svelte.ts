/**
 * The inline rename editor's two questions: the extension change and the name conflict.
 *
 * This owns what each dialog shows and what its answers do. The flow (`rename-flow.svelte.ts`)
 * decides when to ask, and the session it owns reaches here through narrow getters and callbacks:
 * an answer that saves lands through the flow's own `land`, so it's judged against the session
 * like any other save.
 */

import { raiseMayBeDeletedToast } from '#lib/file-operations/delete/may-be-deleted-toast.js'
import { refreshListing, moveToTrash, type RenameValidityResult } from '#lib/tauri-commands/index.js'
import { asMutationError } from '#lib/file-operations/mutation-error.js'
import { mutationErrorNamesNextStep, renderMutationError } from '#lib/file-operations/mutation-error-messages.js'
import { fileExtension, kindOfRenamedName, withExtension } from '#lib/utils/file-extension.js'
import { addToastForPane, type ToastOriginPane } from '#lib/ui/toast/index.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { getVolumes } from '#lib/stores/volume-store.svelte.js'
import {
  performRename,
  type RenameConflictResolution,
  type RenameResult,
  type RenameSettled,
} from './rename-operations'
import { showRenameRefusal } from './rename-refusal-toast'
import type { RenameSessionId, RenameTarget, createRenameState } from './rename-state.svelte'
import { paneOffersTrash } from '../pane/file-operations/trash-availability'
import { joinPath } from '#lib/path/grammar.js'

export interface ExtensionDialogState {
  oldExtension: string
  newExtension: string
  isDirectory: boolean
}

export interface ConflictDialogState {
  validity: RenameValidityResult
  trimmedName: string
  /** Whether the file being clobbered has a Trash to go to, read when the dialog opened. */
  supportsTrash: boolean
}

export interface RenameDialogAnswersDeps {
  rename: ReturnType<typeof createRenameState>
  /** Owning pane, so the answers' toasts stay pane-scoped. */
  paneId: ToastOriginPane
  getListingId: () => string
  getCurrentPath: () => string
  getVolumeId: () => string
  /** Saves the editor's name again, past the extension question the person just answered. What holds the
   *  name is looked at anew, so a name that's still taken is asked about with what's there now. */
  saveSkippingExtensionCheck: () => void
  /** The flow's own landing for a save, judged against the session that sent it. */
  land: (result: RenameResult, target: RenameTarget, trimmedName: string, sessionId: RenameSessionId) => void
  /** Ends the session with nothing (more) saved, handing focus back. */
  closeAndRefocus: () => void
}

/**
 * A rename onto the name the Trash just freed, worded for something new holding it. With the editor still open the
 * notice names the key that goes on; a slow volume's answer comes after it closed.
 */
function sayingTakenAgain(result: RenameResult, name: string, editorIsOpen: boolean): RenameResult {
  if (result.type === 'still-renaming') {
    return { type: 'still-renaming', settled: result.settled.then((end) => (isTaken(end) ? takenAgain(name) : end)) }
  }
  if (!isTaken(result)) return result
  if (!editorIsOpen) return takenAgain(name)
  const message = tString('fileExplorer.rename.takenAgainPressEnter', { name })
  return { type: 'error', message, namesNextStep: true, isNews: true }
}

function isTaken(end: RenameResult | RenameSettled): boolean {
  return end.type === 'error' && end.nameTaken === true
}

function takenAgain(name: string): Extract<RenameSettled, { type: 'error' }> {
  return { type: 'error', message: tString('fileExplorer.rename.takenAgain', { name }), namesNextStep: true }
}

export function createRenameDialogAnswers(deps: RenameDialogAnswersDeps) {
  const { rename } = deps

  let extensionDialogState = $state<ExtensionDialogState | null>(null)
  let conflictDialogState = $state<ConflictDialogState | null>(null)

  /** The name holds another item than the question showed: asks about that one. `false` once the person moved on. */
  function askAgain(sessionId: RenameSessionId): boolean {
    if (!rename.active || rename.isSuperseded(sessionId)) return false
    // The next question takes the focus from the editor, as the first one did.
    rename.requestRefocus()
    deps.saveSkippingExtensionCheck()
    return true
  }

  /** The overwrite-to-Trash answer: the clobbered file goes to the Trash, then the rename runs. */
  function trashThenRename(
    target: RenameTarget,
    trimmedName: string,
    sessionId: RenameSessionId,
    volumeId: string,
    existing: RenameValidityResult['conflict'],
  ) {
    // By the name the folder has for it, which can spell what the person typed another way ("é" in one part or two).
    const conflictPath = joinPath(target.parentPath, existing?.name ?? trimmedName)
    void moveToTrash(conflictPath, existing?.seen ?? null, target.initiator)
      .then((mayBeDeleted) => {
        raiseMayBeDeletedToast(mayBeDeleted)
        // ❗ Not forced: the answer was about the file that just went, ❌ never one that came since.
        return performRename(target, trimmedName, false, volumeId)
      })
      .then((result) => {
        const editorIsOpen = rename.active && !rename.isSuperseded(sessionId)
        deps.land(sayingTakenAgain(result, trimmedName, editorIsOpen), target, trimmedName, sessionId)
      })
      .catch((e: unknown) => {
        const failure = asMutationError(e)
        // One that left by itself is no reason to stop either: the name is free, or something else has it.
        const isAnotherOne = failure?.type === 'replacesAnotherItem' || failure?.type === 'notFound'
        if (isAnotherOne && askAgain(sessionId)) return
        if (failure?.type === 'timedOut') {
          addToastForPane(deps.paneId, tString('fileExplorer.pane.trashUnconfirmedToast'), {
            level: 'warn',
            dismissal: 'persistent',
          })
          // Unforced: a top-up after an unconfirmed rename.
          void refreshListing(deps.getListingId(), false)
        } else {
          // Worded in the user's language either way: a value that never
          // reached the typed path reads as the backend's own honest
          // fallback rather than as raw English.
          showRenameRefusal(deps.paneId, {
            message: renderMutationError(
              failure ?? { type: 'unexpected', detail: '' },
              target.isDirectory ? 'folder' : 'file',
            ),
            namesNextStep: failure !== null && mutationErrorNamesNextStep(failure),
          })
        }
        if (rename.isSuperseded(sessionId)) return
        deps.closeAndRefocus()
      })
  }

  return {
    get extensionDialogState() {
      return extensionDialogState
    },
    get conflictDialogState() {
      return conflictDialogState
    },
    /** Either question is on screen, so the dialog, not a click on it, owns the decision. */
    get isAsking() {
      return extensionDialogState !== null || conflictDialogState !== null
    },

    askExtension(result: Extract<RenameResult, { type: 'extension-ask' }>, target: RenameTarget) {
      extensionDialogState = {
        oldExtension: result.oldExtension,
        newExtension: result.newExtension,
        isDirectory: target.isDirectory,
      }
    },

    askConflict(result: Extract<RenameResult, { type: 'conflict' }>, trimmedName: string) {
      // Snapshot at open: the dialog lives for a few seconds, and the answer
      // decides which buttons it draws, so re-deriving it mid-dialog could move
      // the primary action under the user's hand.
      conflictDialogState = {
        validity: result.validity,
        trimmedName,
        supportsTrash: paneOffersTrash(deps.getVolumeId(), deps.getCurrentPath(), getVolumes()),
      }
    },

    /** The session ended: neither question is still waiting for an answer. */
    dismiss() {
      extensionDialogState = null
      conflictDialogState = null
    },

    // The answers are arrows: the flow hands them to `FilePane` unbound.
    keepOldExtension: () => {
      extensionDialogState = null
      if (rename.target) {
        // Put the old extension back, also when the edit removed it or added one
        // where there was none, so "Keep" always means the original extension.
        const { originalName, nameKind } = rename.target
        const oldExt = fileExtension(originalName, nameKind)
        const typed = rename.getTrimmedName()
        rename.setCurrentName(withExtension(typed, oldExt, kindOfRenamedName(nameKind, typed)))
      }
      rename.requestRefocus()
    },

    useNewExtension: () => {
      extensionDialogState = null
      deps.saveSkippingExtensionCheck()
    },

    resolveConflict: (resolution: RenameConflictResolution) => {
      const target = rename.target
      const sessionId = rename.sessionId
      const trimmedName = conflictDialogState?.trimmedName
      const existing = conflictDialogState?.validity.conflict ?? null
      conflictDialogState = null

      if (!target || !trimmedName) {
        deps.closeAndRefocus()
        return
      }

      // Read as the person answers: the pane may move on while the Trash works.
      const volumeId = deps.getVolumeId()
      switch (resolution) {
        case 'overwrite-trash':
          trashThenRename(target, trimmedName, sessionId, volumeId, existing)
          break
        case 'overwrite-delete':
          void performRename(target, trimmedName, true, volumeId, existing?.seen).then((result) => {
            if (result.type === 'error' && result.anotherItem && askAgain(sessionId)) return
            deps.land(result, target, trimmedName, sessionId)
          })
          break
        case 'cancel':
          deps.closeAndRefocus()
          break
        case 'continue':
          rename.requestRefocus()
          break
      }
    },
  }
}
