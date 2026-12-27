/**
 * "Ask Finder to delete" on the toast of a trash that a cloud drive refused part of: a new trash of
 * exactly the items it kept, allowed to ask Finder. Built by `dialog-state.svelte.ts`. The error
 * dialog's own button for a trash refused whole is in `transfer-error-dialog.svelte.ts`.
 */

import { offersAskFinder } from '#lib/file-operations/delete/ask-finder.js'
import type { TrashRefusedItems } from '#lib/ipc/bindings.js'
import { getAppLogger } from '#lib/logging/logger.js'
import { parentOrRoot } from '#lib/path/grammar.js'
import { DEFAULT_VOLUME_ID } from '#lib/tauri-commands/storage.js'
import type { DialogStateDeps, OperationStartVerdict, TransferProgressPropsData } from './dialog-props'
import { askFinderPropsFrom } from './restart-props'

const log = getAppLogger('fileExplorer')

export interface AskFinderStartsDeps extends Pick<DialogStateDeps, 'getRightPaneRef'> {
  /** Whether an operation holds the progress dialog. */
  progressSlotTaken: () => boolean
  startBirthOperation: (props: TransferProgressPropsData) => OperationStartVerdict
  startInBackground: (props: TransferProgressPropsData) => void
}

export function createAskFinderStarts(deps: AskFinderStartsDeps) {
  /** The partly refused trash's "Ask Finder to delete", or `null` where it has nothing to offer. */
  function askFinderAction(
    props: TransferProgressPropsData | null,
    refused: TrashRefusedItems | null | undefined,
  ): (() => void) | null {
    const paths = refused?.finderMayTrash ?? []
    if (props === null || !offersAskFinder(paths)) return null
    return () => {
      askFinderAfterPartialTrash(askFinderPropsFrom(props, paths))
    }
  }

  /** "Ask Finder to delete" for a trash this window didn't start (an adopted one): no birth
   *  context to start from, so a background trash of `paths` from their own folder, which needs
   *  no progress slot and touches no birth state. */
  function askFinderWithoutBirth(paths: string[]): void {
    const folder = parentOrRoot(paths[0] ?? '/')
    askFinderAfterPartialTrash({
      operationType: 'trash',
      sourcePaths: paths,
      sourceFolderPath: folder,
      // The pane showing that folder, if one does, is the one whose rows the trash takes.
      sourcePaneSide: deps.getRightPaneRef()?.getCurrentPath() === folder ? 'right' : 'left',
      previewId: null,
      sourceVolumeId: DEFAULT_VOLUME_ID,
      initiator: 'user',
      duplicateFollowUp: 'nothing',
      startInBackground: true,
      askFinderToTrash: true,
    })
  }

  /** "Ask Finder to delete" from a partly refused trash's toast. With the progress dialog still
   *  up (kept open on its done state), it runs in the background, which needs no slot. */
  function askFinderAfterPartialTrash(props: TransferProgressPropsData): void {
    log.info('trash asked Finder from the refusal toast')
    if (props.startInBackground || deps.progressSlotTaken()) {
      deps.startInBackground({ ...props, startInBackground: true })
    } else {
      deps.startBirthOperation(props)
    }
  }

  return { askFinderAction, askFinderWithoutBirth }
}
