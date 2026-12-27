// Editing servers' files in the person's own apps: the list, the actions, and the four events.
// Thin wrappers over the typed `commands.*` bindings; `#lib/remote-edit/` is the consumer.

import { commands, events } from '#lib/ipc/bindings.js'
import { throwActionFailure, throwPutBackFailure } from '#lib/remote-edit/failures.js'
import { forwardIpc, listenEvent, unwrapIpc, unwrapVoidIpc } from './ipc-types'

/** Everything being edited, once, for a window that just opened. {@link onRemoteEditsChanged} carries every change. */
export const listRemoteEdits = forwardIpc(() => commands.listRemoteEdits)

/** Uploads a file's newest save now. Also "try again" after a refusal. */
export const uploadRemoteEditNow = unwrapVoidIpc(() => commands.uploadRemoteEditNow, throwActionFailure)

/** Whether this file's saves upload by themselves, whatever the setting says. */
export const setRemoteEditAutoUpload = unwrapVoidIpc(() => commands.setRemoteEditAutoUpload, throwActionFailure)

/** Answers a conflict, by the id its status carries: an answer to one that's over does nothing. */
export const resolveRemoteEditConflict = unwrapVoidIpc(() => commands.resolveRemoteEditConflict, throwActionFailure)

/** Says that what answers at the server's address is the person's server, by the id its status carries. */
export const acceptRemoteEditPlace = unwrapVoidIpc(() => commands.acceptRemoteEditPlace, throwActionFailure)

/** Uploads the edit of a file that's gone from the server as a new file in its folder. */
export const saveRemoteEditAsCopy = unwrapVoidIpc(() => commands.saveRemoteEditAsCopy, throwActionFailure)

/** The two versions a conflict is between, for the compare window. */
export const compareRemoteEdit = unwrapIpc(() => commands.compareRemoteEdit, throwActionFailure)

/** Looks at what putting an original back would meet. Changes nothing, and asks the server. */
export const preparePutBack = unwrapIpc(() => commands.preparePutBack, throwPutBackFailure)

/** Puts the original back over exactly what {@link preparePutBack} showed. */
export const confirmPutBack = unwrapIpc(() => commands.confirmPutBack, throwPutBackFailure)

/** Stops editing a file, or cancels one that's still downloading. */
export const stopRemoteEdit = unwrapVoidIpc(() => commands.stopRemoteEdit, throwActionFailure)

/** Shows an earlier run's leftover in the OS's file manager. */
export const showRemoteEditOrphan = unwrapVoidIpc(() => commands.showRemoteEditOrphan, throwActionFailure)

/** Moves an earlier run's leftover to the trash. */
export const trashRemoteEditOrphan = unwrapVoidIpc(() => commands.trashRemoteEditOrphan, throwActionFailure)

/** Something about the files being edited moved. Carries the whole list. */
export const onRemoteEditsChanged = listenEvent(() => events.remoteEditsChanged)

/** How opening a server's file ended, one the person canceled aside. */
export const onRemoteEditOpenEnded = listenEvent(() => events.remoteEditOpenEnded)

/** Worth a notification, for a file the person may not be looking at. */
export const onRemoteEditNotice = listenEvent(() => events.remoteEditNotice)

/** Open the list: the person came back to Cmdr after a notice about this file. */
export const onRemoteEditListRequested = listenEvent(() => events.remoteEditListRequested)
