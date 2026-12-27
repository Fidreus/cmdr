/**
 * Putting the original back, from the list, the “Stopped editing” toast, or the operation log: look
 * at the server first, ask with what's there, then do it over exactly that. One question at a time.
 *
 * The backend's check is good once and names one version of the server's file, so a yes can never
 * land on a version nobody was shown: when the file moved on, it answers with a new check to ask again.
 */

import { confirmPutBack, preparePutBack } from '#lib/tauri-commands/index.js'
import type { PutBackCheck, PutBackRefusal, PutBackTarget } from '#lib/ipc/bindings.js'
import { getAppLogger } from '#lib/logging/logger.js'
import { asPutBackFailure } from './failures'
import { editById, remoteEditState, type PutBackPhase } from './remote-edit-state.svelte'
import { dropWish, wishFor } from './wishes'
import { sayPutBackDone, sayPutBackRefused } from './plain-toasts'

const log = getAppLogger('remote-edit')

/** Bumped by every ask and close, so an answer nobody waits for any more changes nothing on screen. */
let generation = 0
/** Runs once the original is back through the operation log, which has a row to re-read. */
let onDone: (() => void) | null = null

function show(phase: PutBackPhase): void {
  if (remoteEditState.putBack !== null) remoteEditState.putBack.phase = phase
}

async function look(target: PutBackTarget): Promise<void> {
  const mine = ++generation
  show({ type: 'checking' })
  try {
    const check = await preparePutBack(target)
    if (mine !== generation) return
    if (remoteEditState.putBack !== null) remoteEditState.putBack.fileName = check.fileName
    show({ type: 'asking', check })
  } catch (error) {
    if (mine !== generation) return
    show(refusedPhase(error))
  }
}

function refusedPhase(error: unknown): Extract<PutBackPhase, { type: 'refused' }> {
  const why = asPutBackFailure(error)
  if (why === null) log.warn('Putting an original back got no answer: {error}', { error })
  return { type: 'refused', why: why ?? { type: 'refused' } }
}

/** Opens the question. `done` runs once the original is back, for the operation log's row. */
export function askPutBack(target: PutBackTarget, { done }: { done?: () => void } = {}): void {
  onDone = done ?? null
  const fileName = target.type === 'session' ? (editById(target.sessionId)?.fileName ?? null) : null
  remoteEditState.putBack = { target, fileName, phase: { type: 'checking' } }
  void look(target)
}

/** “Try again” after a refusal that can end differently. */
export function lookAgain(): void {
  if (remoteEditState.putBack !== null) void look(remoteEditState.putBack.target)
}

/** Takes the question down. One already answered with yes goes on, and a toast says how it went. */
export function closePutBack(): void {
  generation++
  remoteEditState.putBack = null
}

export async function confirmPutBackNow(check: PutBackCheck): Promise<void> {
  const flow = remoteEditState.putBack
  if (flow === null || flow.phase.type !== 'asking') return
  const { target } = flow
  const mine = ++generation
  const done = onDone
  const isWatched = (): boolean => mine === generation
  show({ type: 'working', check })
  // Before the command, whose first list can beat its answer.
  if (target.type === 'session' && editById(target.sessionId) !== undefined) {
    wishFor(target.sessionId, { type: 'putBack' })
  }
  try {
    const outcome = await confirmPutBack(check.checkId)
    if (outcome.type === 'changedAgain') {
      if (target.type === 'session') dropWish(target.sessionId)
      // With nobody looking any more, nobody can say yes to the new version either.
      tell({ type: 'asking', check: outcome.check }, { type: 'refused' }, isWatched())
      return
    }
    if (isWatched()) closePutBack()
    if (outcome.type === 'started') return
    sayPutBackDone(check)
    done?.()
  } catch (error) {
    if (target.type === 'session') dropWish(target.sessionId)
    const phase = refusedPhase(error)
    tell(phase, phase.why, isWatched())
  }
}

/** In the dialog while it's up, else as a toast: a yes that came to nothing is never silent. */
function tell(phase: PutBackPhase, why: PutBackRefusal, isWatched: boolean): void {
  if (isWatched) show(phase)
  else sayPutBackRefused(why)
}
