/**
 * What a new-folder / new-file dialog shows while its create waits for a share
 * that dropped, and how its Cancel reaches that wait.
 *
 * The backend says it (smart backend): an instant op waiting out an outage
 * reports `activity.waitingOn: 'reconnecting'` with the volume's name on its
 * `write-progress` (`crates/cmdr-operations/src/instant_outage.rs`), under the
 * operation id the `StillRunning` reply carried (`create-submission.svelte.ts`).
 * This reads it through the operation's session, the same one the queue row
 * reads, so the two can't disagree, and cancels through it too.
 */

import { bindOperationSession } from './operation-session/bind-operation-session.svelte'
import { waitLineFor } from './transfer/transfer-stall'

export interface CreateWait {
  /** The volume the create is waiting to come back, or `null` while it isn't waiting. */
  readonly waitingFor: string | null
  /** Stops the wait: the create ends as cancelled, and nothing is made. */
  cancel(): void
}

/** Binds this dialog to the operation `operationId()` names. Call from a component's init. */
export function bindCreateWait(operationId: () => string | null): CreateWait {
  const session = bindOperationSession(operationId)
  return {
    get waitingFor(): string | null {
      const line = waitLineFor(session.current?.progress?.activity)
      return line?.kind === 'reconnecting' ? line.volumeName : null
    },
    cancel(): void {
      void session.current?.cancel()
    },
  }
}
