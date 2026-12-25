/**
 * Where the engine's own comparison of a parked clash's two files stands, as the
 * session holds it, plus the one command: comparing again after a file couldn't
 * be read.
 *
 * It lives on the session because the prompt can be built after the events went
 * by, and because a session is one operation's: conflict ids are only unique
 * WITHIN an operation, so a verdict kept anywhere shared would let one
 * operation's first clash paint another's.
 *
 * The status always NAMES its clash, and a view shows it only for the clash on
 * its screen. Ids rise within an operation, so a word about an older clash than
 * the one held is late and dropped.
 */

import { retryConflictCompare } from '#lib/tauri-commands/index.js'
import type {
  ConflictCompareVerdict,
  ConflictId,
  WriteConflictComparedEvent,
  WriteConflictCompareProgressEvent,
} from '#lib/ipc/bindings.js'
import { getAppLogger } from '#lib/logging/logger.js'

const log = getAppLogger('operationSession')

export interface ConflictCompareStatus {
  conflictId: ConflictId
  bytesCompared: number
  /** `null` until the first progress event says. */
  totalBytes: number | null
  /** `null` while the two are being compared. */
  verdict: ConflictCompareVerdict | null
}

export interface ConflictCompareState {
  readonly status: ConflictCompareStatus | null
  applyProgress: (event: WriteConflictCompareProgressEvent) => void
  applyCompared: (event: WriteConflictComparedEvent) => void
  /** Compares the clash's files again; only an unreadable verdict takes it. Shows
   *  as comparing at once, and falls back to that verdict when nothing started. */
  retry: (conflictId: ConflictId) => Promise<boolean>
}

/** ❌ Never call this directly: the session composes it. */
export function createConflictCompareState(operationId: string): ConflictCompareState {
  let status = $state.raw<ConflictCompareStatus | null>(null)

  function adopt(next: ConflictCompareStatus): void {
    if (status !== null && next.conflictId < status.conflictId) return
    status = next
  }

  return {
    get status(): ConflictCompareStatus | null {
      return status
    },

    applyProgress({ conflictId, bytesCompared, totalBytes }: WriteConflictCompareProgressEvent): void {
      adopt({ conflictId, bytesCompared, totalBytes, verdict: null })
    },

    applyCompared({ conflictId, verdict }: WriteConflictComparedEvent): void {
      adopt({ conflictId, bytesCompared: 0, totalBytes: null, verdict })
    },

    async retry(conflictId: ConflictId): Promise<boolean> {
      const unreadable = status
      if (unreadable?.conflictId !== conflictId || unreadable.verdict?.type !== 'unreadable') return false
      const comparing = { conflictId, bytesCompared: 0, totalBytes: null, verdict: null }
      status = comparing
      let started = false
      try {
        started = await retryConflictCompare(operationId, conflictId)
      } catch (error) {
        log.warn('Couldn’t compare the clash on op={operationId} again: {error}', { operationId, error })
      }
      // An event that landed meanwhile is newer than the refusal.
      if (!started && status === comparing) status = unreadable
      return started
    },
  }
}
