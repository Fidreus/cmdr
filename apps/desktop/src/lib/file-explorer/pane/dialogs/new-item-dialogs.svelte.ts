/**
 * The New folder and New file dialogs' slots: what each opened on, and where the cursor lands once
 * the item exists. Built by `dialog-state.svelte.ts`. Creating the item is the dialog's own work
 * (`#lib/file-operations/mkdir`, `mkfile`).
 */

import { findFileIndex, onDirectoryDiff } from '#lib/tauri-commands/index.js'
import { moveCursorToNewFolder } from '#lib/file-operations/mkdir/new-folder-operations.js'
import { joinPath } from '#lib/path/grammar.js'
import { pathCrossesArchiveBoundary } from '../volume/archive-paths'
import type { DialogStateDeps, NewFileDialogPropsData, NewFolderDialogPropsData } from './dialog-props'

export type NewItemDialogsDeps = Pick<
  DialogStateDeps,
  'getLeftPaneRef' | 'getRightPaneRef' | 'getShowHiddenFiles' | 'onRefocus' | 'onOpenInEditor'
>

export function createNewItemDialogs(deps: NewItemDialogsDeps) {
  let showNewFolderDialog = $state(false)
  let newFolderDialogProps = $state.raw<NewFolderDialogPropsData | null>(null)

  let showNewFileDialog = $state(false)
  let newFileDialogProps = $state.raw<NewFileDialogPropsData | null>(null)

  function showNewFolder(props: NewFolderDialogPropsData) {
    newFolderDialogProps = props
    showNewFolderDialog = true
  }

  function showNewFile(props: NewFileDialogPropsData) {
    newFileDialogProps = props
    showNewFileDialog = true
  }

  function handleNewFolderCreated(folderName: string) {
    const paneRef = newFolderDialogProps?.pane === 'right' ? deps.getRightPaneRef() : deps.getLeftPaneRef()
    const paneListingId = paneRef?.getListingId()
    const hasParent = paneRef?.hasParentEntry()

    showNewFolderDialog = false
    newFolderDialogProps = null
    deps.onRefocus()

    if (!paneListingId) return
    void moveCursorToNewFolder(
      paneListingId,
      folderName,
      paneRef,
      hasParent ?? false,
      deps.getShowHiddenFiles(),
      onDirectoryDiff,
      (args) => findFileIndex(args.listingId, args.filename, args.showHiddenFiles),
    )
  }

  function handleNewFolderCancel() {
    showNewFolderDialog = false
    newFolderDialogProps = null
    deps.onRefocus()
  }

  function handleNewFileCreated(fileName: string) {
    const paneRef = newFileDialogProps?.pane === 'right' ? deps.getRightPaneRef() : deps.getLeftPaneRef()
    const paneListingId = paneRef?.getListingId()
    const hasParent = paneRef?.hasParentEntry()
    const currentPath = newFileDialogProps?.currentPath ?? ''

    showNewFileDialog = false
    newFileDialogProps = null
    deps.onRefocus()

    if (paneListingId) {
      void moveCursorToNewFolder(
        paneListingId,
        fileName,
        paneRef,
        hasParent ?? false,
        deps.getShowHiddenFiles(),
        onDirectoryDiff,
        (args) => findFileIndex(args.listingId, args.filename, args.showHiddenFiles),
      )
    }

    // Open the newly created file in the default editor — but NOT for a file
    // created inside a zip: that's an async managed archive-edit, so the entry
    // doesn't exist yet when this runs (the create returns an op id, not a
    // landed path), and an archive-inner path isn't openable in an external
    // editor anyway. The cursor still lands on it after the edit's refresh.
    if (pathCrossesArchiveBoundary(currentPath)) return
    const fullPath = joinPath(currentPath, fileName)
    deps.onOpenInEditor(fullPath)
  }

  function handleNewFileCancel() {
    showNewFileDialog = false
    newFileDialogProps = null
    deps.onRefocus()
  }

  /** Takes down whichever is up, without a refocus. Whether one was. */
  function close(): boolean {
    const wasOpen = showNewFolderDialog || showNewFileDialog
    showNewFolderDialog = false
    newFolderDialogProps = null
    showNewFileDialog = false
    newFileDialogProps = null
    return wasOpen
  }

  return {
    get showNewFolderDialog() {
      return showNewFolderDialog
    },
    get newFolderDialogProps() {
      return newFolderDialogProps
    },
    get showNewFileDialog() {
      return showNewFileDialog
    },
    get newFileDialogProps() {
      return newFileDialogProps
    },
    showNewFolder,
    showNewFile,
    handleNewFolderCreated,
    handleNewFolderCancel,
    handleNewFileCreated,
    handleNewFileCancel,
    close,
  }
}
