// The quit gate's IPC surface. The backend owns the decision and the clock
// (`src-tauri/src/quit/`); the frontend renders the prompt and sends one of three
// answers. Any answer may arrive late, or never — the gate's own deadline
// still fires, which is the whole point of the design.

import { commands, events } from '#lib/ipc/bindings.js'
import { forwardIpc, listenEvent, listenVoidEvent } from './ipc-types'

export type { QuitAnswer, QuitRequested, UnsentEdit } from '#lib/ipc/bindings.js'

/** The user pressed Quit. The backend stops every operation and exits.
 *  `noQuitPending` means the answer changed nothing: the countdown had already
 *  run out, or another surface answered first. */
export const quitConfirm = forwardIpc(() => commands.quitConfirm)

/** The user pressed "Keep working". The countdown is removed, not deferred. */
export const quitCancel = forwardIpc(() => commands.quitCancel)

/** The person pressed "Upload and quit": edits of servers' files upload first, then the app exits.
 *  {@link onQuitWaitsForUploads} says for how long at most; the other two answers still work. */
export const quitAfterUploading = forwardIpc(() => commands.quitAfterUploading)

/** Cmdr's own Quit, where no app menu owns it (Windows and Linux): the same backend path closing
 *  the main window takes, so with work in flight the quit gate asks first. ❌ Never `exit()` from
 *  `@tauri-apps/plugin-process`: it skips the gate. The promise may never settle: the app is exiting. */
export const quitApp = forwardIpc(() => commands.quitApp)

/** Quit and open Cmdr again (the update toast's Restart, onboarding's "Restart Cmdr"). The
 *  quit goes through the gate like ⌘Q, so with work in flight the person is asked first. ❌ Never
 *  `relaunch()` from `@tauri-apps/plugin-process`: on macOS its `open -n` leaves a second Dock
 *  icon (`apps/desktop/src-tauri/src/quit/relaunch.rs`). The promise may never settle: the app is exiting. */
export const relaunchApp = forwardIpc(() => commands.relaunchApp)

/** Subscribe to the backend holding a quit: what's still running, and how long
 *  the user has. Returns an `UnlistenFn`; call it on teardown or you leak the
 *  listener. */
export const onQuitRequested = listenEvent(() => events.quitRequested)

/** Subscribe to "Upload and quit" having started: the prompt stays up while the uploads run. */
export const onQuitWaitsForUploads = listenEvent(() => events.quitWaitsForUploads)

/** Subscribe to a held quit being called off. The dialog closes itself when the
 *  person clicks "Keep working"; this fires for the answers that come from
 *  somewhere else (an agent over MCP), where nothing else takes the prompt
 *  down. */
export const onQuitCalledOff = listenVoidEvent(() => events.quitCalledOff)
