/**
 * The Change attributes dialog's slot: what it opened on, and the hand-off of its confirm to the
 * progress dialog, which starts the operation (`transfer-dispatch.ts`, `operationType:
 * 'attributes'`) and shows its progress, done state, and Undo like any other operation's.
 *
 * Its own module, built by `dialog-state.svelte.ts` with the one birth start every operation
 * takes, so the confirm can't open a second progress dialog over one already running.
 */

import type { AttributeChangeRequest } from '#lib/ipc/bindings.js'
import type { AttributesDialogPropsData, OperationStartVerdict, TransferProgressPropsData } from './dialog-props'

export interface AttributesDialogDeps {
  /** The birth start every operation takes (refuses an occupied progress slot, and says so). */
  startBirthOperation: (props: TransferProgressPropsData) => OperationStartVerdict
  onRefocus: () => void
}

export function createAttributesDialog(deps: AttributesDialogDeps) {
  let props = $state.raw<AttributesDialogPropsData | null>(null)

  return {
    get props() {
      return props
    },

    show: (opening: AttributesDialogPropsData) => {
      props = opening
    },

    /** The person confirmed: only what they touched goes, on the paths read at open. */
    confirm: (change: AttributeChangeRequest) => {
      const opened = props
      if (!opened) return
      props = null
      deps.startBirthOperation({
        operationType: 'attributes',
        sourcePaths: opened.sourcePaths,
        sourceFolderPath: opened.sourceFolderPath,
        sourcePaneSide: opened.sourcePaneSide,
        sourceVolumeId: opened.sourceVolumeId,
        previewId: null,
        fileCount: opened.fileCount,
        folderCount: opened.folderCount,
        initiator: opened.initiator,
        // It changes items in place, so there is never a copy to name.
        duplicateFollowUp: 'nothing',
        attributesChange: change,
      })
    },

    cancel: () => {
      props = null
      deps.onRefocus()
    },

    /** Takes the dialog down without a refocus (dismiss-all, MCP close). Whether one was up. */
    close(): boolean {
      const wasOpen = props !== null
      props = null
      return wasOpen
    },
  }
}
