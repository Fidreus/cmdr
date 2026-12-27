/**
 * The stop ledger: which turns the user stopped here, and which terminal ends which one.
 *
 * A Stop ends the turn on screen at once, but the backend's round runs on and says how it ended
 * later. Until then the stop waits here, and the stream reducer asks this file before it applies a
 * thread's event to the turn it is showing. `DETAILS.md` § The streaming model has the why.
 */

import { getAppLogger } from '#lib/logging/logger.js'
import type { CancelOutcomeView } from '#lib/ipc/bindings.js'
import { cancelAskCmdr, type AskCmdrStreamEvent } from '#lib/tauri-commands/index.js'
import { stampAnswer } from './ask-cmdr-live-rounds'
import type { AssistantItem, RailMessage } from './ask-cmdr-messages'
import { settleAssistant } from './ask-cmdr-state.svelte'
import { settleTurnGroups } from './ask-cmdr-tool-groups.svelte'

const log = getAppLogger('askCmdr')

/** A user bubble this rail put up itself, on Send. */
export type TypedOpener = Extract<RailMessage, { kind: 'user' }>

/**
 * A turn the user stopped here, waiting for the backend to say how it ended. Until then every
 * event of its thread is still that turn's (a new send queues behind it), so they apply to the
 * stopped bubble, or are dropped, and never re-enter the working state.
 */
export interface PendingStop {
  conversationId: number
  /** The stopped turn's bubble, `null` when it hadn't opened one yet. */
  bubble: AssistantItem | null
  /** The user bubble this rail typed for the stopped turn, still waiting for its id. */
  opener: TypedOpener | null
  /** The send that started the turn, so a send the backend refused (no turn, so no terminal
   * coming) takes its stop back. `null` for a turn this rail didn't send (a wake, or one a
   * reload adopted). */
  send: symbol | null
  /** The stopped turn's run, which its terminal carries; `null` while the rail hadn't learned it
   * (a send whose answer hasn't come back yet, which then fills it in). */
  run: number | null
}

/** Oldest first. A terminal settles the stop of its own run, else the oldest of its thread whose
 * run is unknown. */
let pendingStops: PendingStop[] = []

/**
 * Runs whose turn the rail already settled before their terminal arrived (a Stop answered
 * `live: 0`: the turn had ended, its terminal still on the way). That terminal is swallowed when
 * it comes, so it can only end its own turn, never one sent since. Capped: a terminal that never
 * comes (lost to a reload) leaves its run here.
 */
let settledRuns: number[] = []
const SETTLED_RUNS_KEPT = 32

/**
 * Stops pressed before their send's thread id came back, by send. A brand-new chat has no thread
 * until the send command answers, but its turn runs all the same, so the stop waits here and
 * sends its cancel the moment the id arrives.
 */
let stopsAwaitingId: Omit<PendingStop, 'conversationId'>[] = []

/** Forget every stop, in every thread. Test isolation only. */
export function resetStops(): void {
  pendingStops = []
  stopsAwaitingId = []
  settledRuns = []
}

/** Forget the stops waiting in one thread: what a load of it shows is the truth from here. */
export function forgetStopsIn(conversationId: number): void {
  pendingStops = pendingStops.filter((stop) => stop.conversationId !== conversationId)
}

/** The oldest stop still waiting in a thread, whose turn owns the thread's events until it ends. */
export function pendingStopIn(conversationId: number): PendingStop | undefined {
  return pendingStops.find((candidate) => candidate.conversationId === conversationId)
}

/** Stop a turn of a known thread: it waits here for its terminal, and the cancel goes out now. */
export function stopTurn(stop: PendingStop): void {
  pendingStops.push(stop)
  requestCancel(stop.conversationId)
}

/** Stop the turn of a send whose thread id isn't back yet: {@link claimStops} cancels it then. */
export function stopOnceThreadKnown(stop: Omit<PendingStop, 'conversationId'>): void {
  stopsAwaitingId.push(stop)
}

/** The backend took `send` into `conversationId` as `run`: its stops learn both, and one pressed
 * before the thread was known sends its cancel now. */
export function claimStops(send: symbol, conversationId: number, run: number): void {
  for (const pending of pendingStops) if (pending.send === send) pending.run = run
  const stop = stopsAwaitingId.find((candidate) => candidate.send === send)
  if (!stop) return
  stopsAwaitingId = stopsAwaitingId.filter((candidate) => candidate !== stop)
  stopTurn({ conversationId, ...stop, run })
}

/**
 * A "load earlier" page joined the bubble `from` with its turn's older half into `to`, a new
 * object. A stop still waiting there follows it, or its terminal would settle a bubble no longer
 * on screen.
 */
export function followJoinedBubble(from: AssistantItem, to: AssistantItem): void {
  for (const stop of pendingStops) if (stop.bubble === from) stop.bubble = to
}

/** Ask the backend to stop the thread's turns; its answer says which terminals are still coming. */
function requestCancel(conversationId: number): void {
  void cancelAskCmdr(conversationId).then(
    (reach) => {
      matchStopsToTerminals(conversationId, reach)
    },
    (e: unknown) => {
      log.warn('Stopping the turn in thread {conversationId} broke: {error}', { conversationId, error: e })
    },
  )
}

/**
 * The backend said what a Stop reached, so the thread waits for exactly the terminals still
 * coming. With no turn live there, none is: every stop it holds settles now, the way a reload
 * would read it, or it would take the thread's NEXT turn's terminal for its own (a watchdog
 * timeout over a turn that had already ended, or one that died). A Stop that also tripped a turn
 * nobody here waits for (a send queued behind a wake) owes one more terminal per such turn; a
 * placeholder takes each, or it would end a turn sent since. A terminal the backend emitted just
 * before the Stop can still arrive after a `live: 0`: its run goes to {@link settledRuns}, so it
 * ends nothing when it comes.
 */
function matchStopsToTerminals(conversationId: number, reach: CancelOutcomeView): void {
  if (reach.live === 0) {
    const settled = pendingStops.filter((stop) => stop.conversationId === conversationId)
    pendingStops = pendingStops.filter((stop) => stop.conversationId !== conversationId)
    for (const { bubble, run } of settled) {
      if (run !== null) settledRuns = [...settledRuns, run].slice(-SETTLED_RUNS_KEPT)
      if (!bubble) continue
      settleAssistant(bubble)
      settleTurnGroups(bubble)
    }
    return
  }
  for (let extra = 1; extra < reach.tripped; extra++) {
    pendingStops.push({ conversationId, bubble: null, opener: null, send: null, run: null })
  }
}

/** Which pending stop a terminal of `run` in `conversationId` settles, or -1 for none. */
function findStopFor(conversationId: number, run: number | null): number {
  const ofThread = (stop: PendingStop) => stop.conversationId === conversationId
  if (run === null) return pendingStops.findIndex(ofThread)
  const own = pendingStops.findIndex((stop) => ofThread(stop) && stop.run === run)
  return own !== -1 ? own : pendingStops.findIndex((stop) => ofThread(stop) && stop.run === null)
}

/** A send the backend refused ran no turn, so no terminal will come for a stop the user gave it. */
export function withdrawStop(send: symbol): void {
  pendingStops = pendingStops.filter((stop) => stop.send !== send)
  stopsAwaitingId = stopsAwaitingId.filter((stop) => stop.send !== send)
}

/**
 * The first terminal after a stop is the stopped turn's: it settles that bubble the way a reload
 * reads its rows, and attaches what the turn spent. It touches nothing else (`streaming`, the
 * watchdog, the review): those ended at the click, and a send since may own them. A `discarded`
 * takes the thread, stops and all, and goes on to the reducer. Returns whether it consumed the
 * event.
 *
 * A terminal ends only its own turn: one of a run the rail already settled is swallowed, a stop
 * waiting on its run takes it, and only then the oldest stop of the thread whose run is unknown.
 * An event with no run (a caller that names none) takes the oldest stop of its thread.
 */
export function settlePendingStop(conversationId: number, run: number | null, event: AskCmdrStreamEvent): boolean {
  if (event.type === 'discarded') {
    pendingStops = pendingStops.filter((stop) => stop.conversationId !== conversationId)
    return false
  }
  if (event.type !== 'done' && event.type !== 'failed' && event.type !== 'stopped') return false
  if (run !== null && settledRuns.includes(run)) {
    settledRuns = settledRuns.filter((settled) => settled !== run)
    return true
  }
  const at = findStopFor(conversationId, run)
  if (at === -1) return false
  const [{ bubble }] = pendingStops.splice(at, 1)
  if (!bubble) return true
  // A stopped turn that answered anyway keeps its answer; one that didn't loses the round it was
  // streaming, which was never stored.
  if (event.type === 'done') stampAnswer(bubble, event.messageId)
  bubble.stats = event.turn
  settleAssistant(bubble)
  settleTurnGroups(bubble)
  return true
}
