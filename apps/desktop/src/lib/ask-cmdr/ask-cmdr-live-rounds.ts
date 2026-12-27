/**
 * The rounds of a turn that is still being written: which bubble and round a live event lands in,
 * and how a stored row seals one. The stream reducer and the stop ledger both fold through here, so
 * a stopped turn's late rows settle its lines the same way a running turn's do.
 *
 * Nothing here knows about the progress watchdog: whoever applies an event resets it.
 */

import type { AssistantItem, RailToolCall, Round } from './ask-cmdr-messages'
import { askCmdrState, streamingAssistant } from './ask-cmdr-state.svelte'
import type { LineRef, ResolvedCall, ToolOutcome, ToolSubject } from '#lib/ipc/bindings.js'

/** The streaming bubble this turn writes into, created if there is none: the turn's first
 * round, or a turn the rail wasn't watching when it started (a wake, or a reload that landed
 * before the turn's first row). A reload that caught rows of the running turn folds its bubble
 * still streaming, so the rest of the turn lands there. */
export function ensureAssistant(): AssistantItem {
  const assistant = streamingAssistant()
  if (assistant) return assistant
  const fresh: AssistantItem = {
    kind: 'assistant',
    id: null,
    // Patched when the opener persists (`userPersisted`), which comes after round 1 streamed.
    turnId: null,
    rounds: [],
    thinking: false,
    stalled: false,
    streaming: true,
    stats: null,
  }
  askCmdrState.messages.push(fresh)
  return fresh
}

/**
 * The round this turn is streaming into, opened if there is none. A round with a `messageId` is
 * SEALED (its row is stored), so a chunk after it starts the next round. That is also what makes
 * a reload mid-turn come out right: every folded round is sealed, so the live chunks that follow
 * open a round of their own instead of writing into a stored one.
 */
export function openRound(): Round {
  return openRoundIn(ensureAssistant())
}

function openRoundIn(assistant: AssistantItem): Round {
  const last = assistant.rounds.at(-1)
  if (last && last.messageId === null) return last
  assistant.rounds.push({ messageId: null, text: '', calls: [] })
  // The pushed object, through the state proxy, so later writes are reactive.
  return assistant.rounds[assistant.rounds.length - 1]
}

/**
 * A round's row persisted, with every call of its final message. The batch is the round's truth:
 * it stamps the row id (sealing the round), gives each line its subject and repeat mark, adds a
 * line whose start never came, and drops a started line the stored message doesn't hold (a
 * nameless call the provider sent and the backend discarded). The k-th call with an id takes the
 * k-th started line with it, as the backend pairs them.
 *
 * The round is the bubble's last one, the round still streaming; a stopped turn passes its own
 * bubble, whose last round may still wait for its row.
 */
export function resolveRound(assistant: AssistantItem, messageId: number, calls: ResolvedCall[]): void {
  let round = assistant.rounds.at(-1)
  if (!round || (round.messageId !== null && round.messageId !== messageId)) round = openRoundIn(assistant)
  const started = round.calls
  const taken: RailToolCall[] = []
  round.messageId = messageId
  round.calls = calls.map((resolved) => {
    const line = started.find((candidate) => candidate.callId === resolved.callId && !taken.includes(candidate)) ?? {
      callId: resolved.callId,
      tool: resolved.tool,
      running: true,
      subject: null,
      outcome: null,
      repeatOf: null,
    }
    taken.push(line)
    return { ...line, tool: resolved.tool, subject: resolved.subject, repeatOf: resolved.repeatOf }
  })
}

/** A call's result row persisted. Found by its line, `(messageId, callId)`: call ids collide
 * across rounds, so the id alone could settle another round's line. */
export function applyToolFinished(line: LineRef, outcome: ToolOutcome, subject: ToolSubject): void {
  const call = findLine(line)
  if (call) {
    call.running = false
    call.outcome = outcome
    call.subject = subject
  }
}

/** The line `ref` names, newest bubble first. Within a round that called one id twice, the first
 * still waiting for its result is the next to finish (results persist in call order). */
function findLine({ messageId, callId }: LineRef): RailToolCall | undefined {
  for (let i = askCmdrState.messages.length - 1; i >= 0; i--) {
    const item = askCmdrState.messages[i]
    if (item.kind !== 'assistant') continue
    const round = item.rounds.find((candidate) => candidate.messageId === messageId)
    if (!round) continue
    const withId = round.calls.filter((candidate) => candidate.callId === callId)
    return withId.find((candidate) => candidate.outcome === null) ?? withId.at(-1)
  }
  return undefined
}

/** The answer round is text-only, so no `toolCallsResolved` stamped it: `done` does, BEFORE the
 * bubble settles, or settling would drop the answer as never stored. */
export function stampAnswer(assistant: AssistantItem, messageId: number): void {
  const last = assistant.rounds.at(-1)
  if (last?.messageId === null) last.messageId = messageId
  else if (last?.messageId !== messageId) assistant.rounds.push({ messageId, text: '', calls: [] })
}
