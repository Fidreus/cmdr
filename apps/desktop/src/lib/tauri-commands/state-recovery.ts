// The notice for a state file Cmdr couldn't read and started fresh (#461): the backend queues one
// per recovery (`src-tauri/src/state_recovery/`), and the main window drains the queue.

import { commands, events } from '#lib/ipc/bindings.js'
import { forwardIpc, listenVoidEvent } from './ipc-types'

/** Every recovery queued since the last call, oldest first. Draining, so each comes back once. */
export const takeStateRecoveries = forwardIpc(() => commands.takeStateRecoveries)

/**
 * Subscribe to `state-recovery-queued`, the nudge that the queue holds something new. It carries
 * nothing: call `takeStateRecoveries` to get it.
 *
 * ⚠️ It reaches EVERY window. Subscribe from the main window only.
 */
export const onStateRecoveryQueued = listenVoidEvent(() => events.stateRecoveryQueued)
