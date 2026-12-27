/**
 * The tag editor's two slots: the popover (what it opened on and where it hangs) and the
 * rename dialog it opens with ⌘R, whose confirm hands the rename to the progress dialog,
 * which starts the operation (`transfer-dispatch.ts`, `operationType: 'tag'`) and shows its
 * progress, Stop, done state, and Undo like any other operation's.
 *
 * Its own module, built by `dialog-state.svelte.ts` with the one birth start every operation
 * takes, so a rename can't open a second progress dialog over one already running.
 */

import type { TagRenameRequest } from '#lib/ipc/bindings.js'
import type { OperationStartVerdict, TransferProgressPropsData } from './dialog-props'

/** What the popover opened on. */
export interface TagEditorOpening {
  /** The cursor row, or the list surface when it isn't rendered. */
  anchor: HTMLElement
  listingId: string
  paths: string[]
  /** The one item's name when `paths` holds one. */
  itemName: string | null
  volumeId: string
  /** The pane's folder: where a rename's scopes start. */
  folderPath: string
  sourcePaneSide: 'left' | 'right'
}

/** What the rename dialog opened on. */
export interface TagRenameOpening {
  /** The tag being renamed, as the popover showed it. */
  tag: { name: string; color: number }
  volumeId: string
  folderPath: string
  sourcePaneSide: 'left' | 'right'
}

export interface TagEditorSlotsDeps {
  /** The birth start every operation takes (refuses an occupied progress slot, and says so). */
  startBirthOperation: (props: TransferProgressPropsData) => OperationStartVerdict
  onRefocus: () => void
}

export function createTagEditorSlots(deps: TagEditorSlotsDeps) {
  let editor = $state.raw<TagEditorOpening | null>(null)
  let rename = $state.raw<TagRenameOpening | null>(null)

  return {
    get editor() {
      return editor
    },
    get rename() {
      return rename
    },
    /** Whether either is up: the panes' keys and file commands wait while one is. */
    get isOpen() {
      return editor !== null || rename !== null
    },

    showEditor: (opening: TagEditorOpening) => {
      editor = opening
    },

    /** The popover closed (Esc, a click outside, or its apply landed). */
    closeEditor: () => {
      editor = null
      deps.onRefocus()
    },

    /** ⌘R in the popover: the rename dialog takes its place. */
    showRename: (tag: { name: string; color: number }) => {
      const opened = editor
      if (!opened) return
      editor = null
      rename = { tag, volumeId: opened.volumeId, folderPath: opened.folderPath, sourcePaneSide: opened.sourcePaneSide }
    },

    /** The person confirmed: the rename starts as an operation, counted by the dialog. */
    confirmRename: (request: TagRenameRequest, itemCount: number) => {
      const opened = rename
      if (!opened) return
      rename = null
      deps.startBirthOperation({
        operationType: 'tag',
        sourcePaths: [opened.folderPath],
        sourceFolderPath: opened.folderPath,
        sourcePaneSide: opened.sourcePaneSide,
        sourceVolumeId: opened.volumeId,
        previewId: null,
        fileCount: itemCount,
        folderCount: 0,
        initiator: 'user',
        // It renames a tag in place, so there is never a copy to name.
        duplicateFollowUp: 'nothing',
        tagRename: request,
      })
    },

    cancelRename: () => {
      rename = null
      deps.onRefocus()
    },

    /** Takes both down without a refocus (dismiss-all, MCP close). Whether one was up. */
    close(): boolean {
      const wasOpen = editor !== null || rename !== null
      editor = null
      rename = null
      return wasOpen
    },
  }
}
