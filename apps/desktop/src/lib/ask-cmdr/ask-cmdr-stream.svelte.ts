/**
 * The live turn: sending a message, folding the stream of events into the thread, and
 * stopping.
 *
 * `applyStreamEvent` is the whole reducer — one arm per `AskCmdrStreamEvent`, each mutating
 * the last assistant message in place. Around it sit the two entry points (`sendMessage`,
 * `stopStreaming`) and the progress watchdog that marks a quiet turn stalled and eventually
 * ends it.
 *
 * **The rail subscribes by CONVERSATION, not by send.** Events arrive for every thread the
 * backend is working on, including wakes nobody asked for, so `handleTurnEvent` keeps only
 * the ones about the thread on screen. That is what makes a reload mid-turn recoverable:
 * the rail reloads, lands on the same thread, and the turn it never stopped writing keeps
 * rendering. `adoptLiveTurn` is the other half — after a reload there is no `assistantStarted`
 * left to hear, so any live event is taken as proof a turn is running.
 *
 * **Stop is local first, settled by the backend.** `stopStreaming` ends the turn on screen at
 * once, but dispatch isn't cancellable: the round's calls still run and store their results. So
 * the stopped bubble waits, as a {@link PendingStop} in `ask-cmdr-stops.ts`, for the backend's
 * terminal, which settles it the way a reload would read it. See `DETAILS.md` § The streaming model.
 */

import { getAppLogger } from '#lib/logging/logger.js'
import { getCloudProvider, getSetting } from '#lib/settings/index.js'
import { refreshRailGate } from './ask-cmdr-gate.svelte'
import { openerItems } from './ask-cmdr-history'
import { applyToolFinished, ensureAssistant, openRound, resolveRound, stampAnswer } from './ask-cmdr-live-rounds'
import type { AssistantItem, RailMessage } from './ask-cmdr-messages'
import type { ManagedAiRefusal, SpendQuestion, TurnStats } from '#lib/ipc/bindings.js'
import {
  discardStagedRenameProposals,
  openStagedRenameReview,
  stageRenameProposal,
} from './ask-cmdr-rename-review.svelte'
import { noteProposalDecided } from './ask-cmdr-decisions'
import {
  askCmdrState,
  insertAboveBubble,
  rememberLongChatDismissal,
  settleAssistant,
  streamingAssistant,
  unstoredCard,
} from './ask-cmdr-state.svelte'
import {
  claimStops,
  forgetStopsIn,
  pendingStopIn,
  resetStops,
  settlePendingStop,
  stopOnceThreadKnown,
  stopTurn,
  withdrawStop,
  type PendingStop,
  type TypedOpener,
} from './ask-cmdr-stops'
import { holdTurnGroupsOpen, settleTurnGroups } from './ask-cmdr-tool-groups.svelte'
import {
  keepGoingAskCmdr,
  sendAskCmdrMessage,
  type AskCmdrErrorKind,
  type AskCmdrStreamEvent,
  type AskCmdrTurn,
  type MessageView,
} from '#lib/tauri-commands/index.js'

const log = getAppLogger('askCmdr')

/** What the turn reducer folds: every event but the one that isn't part of a turn. */
type TurnEvent = Exclude<AskCmdrStreamEvent, { type: 'proposalDecided' }>

/** How long a turn may go without any event before its bubble says so, and before the rail
 * gives up on it entirely. The give-up is a backstop for a backend that went away: it sits past
 * the backend's own stall window (`STREAM_STALL_TIMEOUT`, 120 s, which also counts the provider's
 * keep-alives the rail never sees), so a live turn always ends with the backend's terminal first.
 * A turn paused on spend has no watchdog at all: it waits on the user. */
const STALL_AFTER_MS = 30_000
const STOP_AFTER_MS = 150_000
let stallTimer: ReturnType<typeof setTimeout> | null = null
let stopTimer: ReturnType<typeof setTimeout> | null = null

/** The run of the turn the rail is streaming, `null` until it is known: from the send's answer,
 * a thread load that found the turn running, or the first event of a turn the rail picked up. */
let liveRun: number | null = null

/**
 * The user bubble `sendMessage` put up for the turn now starting, waiting for `userPersisted` to
 * give it its id. Kept by reference because a turn can also open with no bubble typed here, and
 * then the last user bubble on screen belongs to an EARLIER turn.
 */
let typedOpener: TypedOpener | null = null

/** The latest send of the chat on screen: the token its {@link PendingStop} carries. `null` once
 * the user leaves that chat ({@link leaveChat}), so a send still in flight can't write into the
 * chat they went to. */
let activeSend: symbol | null = null

/** Sends from a chat with no thread yet, still waiting for the id. */
let sendsAwaitingId = 0

/**
 * Turn events that arrived while a send waited for its thread id, with no thread on screen to
 * apply them to. The backend may announce a turn before the command's answer lands; the answer
 * then claims its own events from here. The rest (another thread's, a wake's) are dropped once no
 * send waits any more. An id comes from the command's answer alone, ❌ never from an event: a
 * wake's `started` in the same moment would hand the fresh chat the wrong thread.
 */
let unclaimedEvents: AskCmdrTurn[] = []

/**
 * Openers stored while a thread load was on its way back. The load may have read the thread before
 * that row, and the event has no thread on screen to land in, so the question (and the id its card
 * takes) would be missing until the next load. The load that lands puts them in.
 */
let heardOpeners: { conversationId: number; messageId: number; opener: MessageView }[] = []

/** No load is on its way any more. */
export function forgetHeardOpeners(): void {
  heardOpeners = []
}

/** Forget every stopped turn and typed opener. Test isolation only; production clears per
 * thread. */
export function resetTurnBookkeeping(): void {
  askCmdrState.awaitingThread = false
  resetStops()
  typedOpener = null
  activeSend = null
  sendsAwaitingId = 0
  unclaimedEvents = []
  liveRun = null
}

/**
 * The user left the chat on screen (New chat, another thread). A send still in flight from it
 * keeps its turn, and its Stop, but no longer owns what the rail shows: its answer won't put its
 * thread on screen, and a refusal won't paint into the chat they went to.
 */
export function leaveChat(): void {
  activeSend = null
  askCmdrState.awaitingThread = false
  typedOpener = null
  liveRun = null
}

/**
 * A thread load put `conversationId` on screen, showing what its rows say. A stop still waiting
 * there is forgotten: if its turn still runs, the load folded it as running and adopts it here,
 * and its terminal ends it like any other.
 *
 * When the backend says a turn runs there, the rail is in that turn now: the load replays no
 * `assistantStarted`, and the turn may stay quiet for a while (a long tool call), so waiting for
 * its next event to adopt it would leave a running turn looking idle. The load names that turn's
 * run (`runningRun`, `null` when none runs), so a Stop before its next event still waits on its
 * own terminal, and a late one after a `live: 0` can't end the turn sent next (#802).
 */
export function resumeThread(
  conversationId: number,
  runningRun: number | null,
  spendQuestion: SpendQuestion | null,
): void {
  forgetStopsIn(conversationId)
  liveRun = runningRun
  askCmdrState.spendQuestion = null
  for (const heard of heardOpeners) {
    if (heard.conversationId === conversationId) applyUserPersisted(heard.messageId, heard.opener)
  }
  if (runningRun === null) return
  adoptLiveTurn()
  // Until the user answers, a turn paused on spend emits at most `costMetered` (its cache refreshes),
  // which carries no question, so the load is the only way the question gets back after a reload.
  if (spendQuestion !== null) applySpendPaused(spendQuestion)
}

/**
 * Answer the spend pause with Keep going. The question leaves the screen now and the watchdog
 * resumes; the backend runs the turn on. A click the backend finds stale (the turn already went on
 * or ended) changes nothing there, and the turn's own events say where it stands.
 */
export function keepGoingPastSpend(): void {
  const conversationId = askCmdrState.conversationId
  if (conversationId === null || askCmdrState.spendQuestion === null) return
  askCmdrState.spendQuestion = null
  resetProgressWatchdog()
  void keepGoingAskCmdr(conversationId).catch((e: unknown) => {
    log.warn('Keep going in thread {conversationId} broke: {error}', { conversationId, error: e })
  })
}

/** The running turn waits on the user's word, so it's quiet on purpose: no stall label, no
 * watchdog timeout over a question the user hasn't answered yet. */
function applySpendPaused(question: SpendQuestion): void {
  askCmdrState.spendQuestion = question
  const assistant = streamingAssistant()
  if (assistant) {
    assistant.thinking = false
    assistant.stalled = false
    assistant.busy = undefined
  }
  clearProgressWatchdog()
}

/** The provider turned the call away as overloaded, and the backend waits to try it again. The
 * bubble says so in place of "thinking…" or the stall line, and the wait counts as progress: the
 * backend is working, and the line says what on. */
function applyProviderBusy(attempt: number, attempts: number): void {
  const assistant = ensureAssistant()
  assistant.thinking = false
  assistant.stalled = false
  assistant.busy = { attempt, attempts, provider: namedCloudProvider() }
  resetProgressWatchdog()
}

// ── Sending + streaming ──────────────────────────────────────────────────────────

/** Send the user's message and stream the answer. No-ops on empty text, while streaming
 * (single-flight per thread; the composer is disabled mid-turn), or while a stopped first send still
 * waits for this chat's thread (`awaitingThread`; the composer's Send waits too). */
export function sendMessage(text: string): void {
  const trimmed = text.trim()
  if (!trimmed || askCmdrState.streaming || askCmdrState.awaitingThread) return
  const attachments = askCmdrState.attachments
  askCmdrState.messages.push({ kind: 'user', id: null, text: trimmed, attachments })
  // Through the state proxy, so `userPersisted` can find it in the list and patch it reactively.
  typedOpener = askCmdrState.messages.at(-1) as TypedOpener
  const send = Symbol('send')
  activeSend = send
  liveRun = null
  askCmdrState.streaming = true
  resetProgressWatchdog()
  askCmdrState.attachments = []
  // The names the user turned down ride this turn only. Clearing them here (not on the
  // response) keeps a retry from re-sending feedback the model already acted on.
  const deniedNames = askCmdrState.deniedNames
  askCmdrState.deniedNames = []
  const fresh = askCmdrState.conversationId === null
  if (fresh) {
    sendsAwaitingId++
    askCmdrState.awaitingThread = true
  }
  void sendAskCmdrMessage(
    askCmdrState.conversationId,
    trimmed,
    attachments,
    deniedNames,
    fresh ? askCmdrState.aboutHandoffId : null,
  ).then(
    (outcome) => {
      if (fresh) stopAwaitingThread(send)
      if (outcome.accepted) {
        claimThread(send, outcome, fresh)
      } else {
        withdrawStop(send)
        // Only the chat that sent it hears the refusal; one the user left shows nothing.
        const gone = outcome.kind === 'aboutCardGone'
        if (activeSend === send && gone) returnMessage()
        // A lost card is news even to someone who pressed Stop: the next send would meet it too.
        if (activeSend === send && (askCmdrState.streaming || gone))
          applyFailed(outcome.kind, outcome.detail, outcome.managed)
        // A switch moved since the rail last looked (in Settings, or in another window).
        // Re-reading turns the rail back into its gate, which carries the way out.
        if (outcome.kind === 'askCmdrOff' || outcome.kind === 'noCloudConsent') void refreshRailGate()
      }
      if (sendsAwaitingId === 0) unclaimedEvents = []
    },
    (e: unknown) => {
      // `sendAskCmdrMessage` turns every Rust refusal into an outcome, so landing here means the
      // invoke itself broke (a missing command, an argument shape that drifted): a Cmdr bug, not
      // the provider. The turn ends as unfinished, with no raw IPC text in front of the person.
      log.error('The send command itself broke, before any provider was involved: {error}', { error: e })
      if (fresh) stopAwaitingThread(send)
      withdrawStop(send)
      if (activeSend === send && askCmdrState.streaming) applyFailed('unfinishedReply', null)
      if (sendsAwaitingId === 0) unclaimedEvents = []
    },
  )
}

/** A fresh chat's `send` was answered, whatever the answer. The chat on screen may send again only if
 * it's the one that sent it: a new chat opened since waits for its own. */
function stopAwaitingThread(send: symbol): void {
  sendsAwaitingId--
  if (activeSend === send) askCmdrState.awaitingThread = false
}

/**
 * A send the person has to change before it can work: take its bubble back out of the thread and hand
 * its text and chips back to the composer, where they outlive a new chat from the card.
 */
function returnMessage(): void {
  const typed = typedOpener ?? askCmdrState.messages.findLast((item): item is TypedOpener => item.kind === 'user')
  if (!typed) return
  // An earlier line saying the same goes too: one is enough.
  askCmdrState.messages = askCmdrState.messages.filter(
    (item) => item !== typed && !(item.kind === 'error' && item.errorKind === 'aboutCardGone'),
  )
  askCmdrState.attachments = [...typed.attachments]
  askCmdrState.returnedText = typed.text
  typedOpener = null
}

/**
 * The backend took `send` into thread `conversationId`. The chat it was typed in takes that
 * thread, unless the user has left it; a Stop pressed before the id was known sends its cancel
 * now; and a fresh chat's events that beat the answer are applied, in order, as if they had
 * arrived just now. The answer also names the turn's run, which its stop (if any) waits on.
 */
function claimThread(
  send: symbol,
  { conversationId, run }: { conversationId: number; run: number },
  fresh: boolean,
): void {
  if (activeSend === send) {
    askCmdrState.conversationId = conversationId
    rememberLongChatDismissal()
    // Spent: the backend holds the card for the thread from here, and no later send may name it.
    askCmdrState.aboutHandoffId = null
    if (askCmdrState.streaming) liveRun = run
  }
  claimStops(send, conversationId, run)
  if (!fresh) return
  const claimed = unclaimedEvents.filter((turn) => turn.conversationId === conversationId)
  unclaimedEvents = unclaimedEvents.filter((turn) => turn.conversationId !== conversationId)
  for (const turn of claimed) handleTurnEvent(turn)
}

/**
 * Stop the in-flight turn. The turn ends on screen now: no cursor, no watchdog, and the review
 * opens over what it staged. Its bubble keeps everything the backend may still store, because the
 * round's calls run on after a cancel; the backend's terminal settles it ({@link PendingStop}).
 * A brand-new chat's turn has no thread id yet: its stop waits for the send's answer and cancels
 * then ({@link stopOnceThreadKnown}), so it reaches the turn all the same.
 */
export function stopStreaming(): void {
  if (!askCmdrState.streaming) return
  const bubble = streamingAssistant()
  const conversationId = askCmdrState.conversationId
  if (conversationId !== null) {
    stopTurn({ conversationId, bubble, opener: typedOpener, send: activeSend, run: liveRun })
  } else if (activeSend !== null) {
    stopOnceThreadKnown({ bubble, opener: typedOpener, send: activeSend, run: liveRun })
  } else {
    // Streaming with no thread is a fresh chat's send, which always has a token: reaching this
    // means a turn the rail can't name, so it can't be stopped from here.
    log.warn('Stop found a running turn with no thread and no send to wait on')
  }
  typedOpener = null
  liveRun = null
  askCmdrState.spendQuestion = null
  if (bubble) {
    bubble.streaming = false
    bubble.thinking = false
    bubble.stalled = false
    bubble.busy = undefined
    holdTurnGroupsOpen(bubble)
  }
  askCmdrState.streaming = false
  clearProgressWatchdog()
  // A stopped turn may still have staged plans, and a staged plan the user never sees is one
  // they can't answer.
  openStagedRenameReview()
}

/**
 * One turn event off the shared stream. Applies it when it is about the thread on screen and
 * drops it otherwise — a wake thinking in another thread must not write into what the user is
 * reading.
 *
 * A fresh chat has no id until its send answers, so what arrives meanwhile waits for that answer
 * to claim it ({@link unclaimedEvents}).
 */
export function handleTurnEvent(turn: AskCmdrTurn): void {
  const { conversationId, run, event } = turn
  if (event.type === 'proposalDecided') {
    // Not part of a turn, so it takes none of the turn rules below: it never waits for a fresh
    // chat's id, and a stopped thread still shows it.
    noteProposalDecided({ conversationId, messageId: event.messageId, decision: event.decision })
    return
  }
  if (event.type === 'userPersisted' && askCmdrState.loadingHistory) {
    heardOpeners.push({ conversationId, messageId: event.messageId, opener: event.opener })
  }
  // Wherever the rail is now: a stop left behind on another thread still needs its terminal.
  if (settlePendingStop(conversationId, run, event)) return
  if (askCmdrState.conversationId === null) {
    if (sendsAwaitingId > 0) unclaimedEvents.push(turn)
    return
  }
  if (conversationId !== askCmdrState.conversationId) return
  const stop = pendingStopIn(conversationId)
  if (stop) {
    applyToStoppedTurn(stop, event)
    return
  }
  // A turn picked up mid-way (a reload, a wake) names its run with its first event.
  if (liveRun === null) liveRun = run
  applyStreamEvent(event)
}

/**
 * An event of a turn the user stopped, before its terminal. What its calls still store settles
 * the stopped bubble's lines, a plan it still stages opens at once (the turn is over on screen,
 * so no turn end is coming to show it), and the rest is dropped: none of it may put the rail
 * back into a working state.
 */
function applyToStoppedTurn(stop: PendingStop, event: TurnEvent): void {
  switch (event.type) {
    case 'toolCallsResolved':
      if (!stop.bubble) return
      resolveRound(stop.bubble, event.messageId, event.calls)
      resetProgressWatchdog()
      // The resolved round's group has a new key; it holds open like the rest until the terminal.
      holdTurnGroupsOpen(stop.bubble)
      return
    case 'toolCallFinished':
      applyToolFinished({ messageId: event.messageId, callId: event.callId }, event.outcome, event.subject)
      resetProgressWatchdog()
      return
    case 'userPersisted':
      applyUserPersisted(event.messageId, event.opener, { typed: stop.opener, bubble: stop.bubble })
      stop.opener = null
      return
    case 'proposalReady':
      stageRenameProposal(event.proposal)
      openStagedRenameReview()
      return
    default:
  }
}

function applyStreamEvent(event: TurnEvent): void {
  switch (event.type) {
    case 'started':
      return
    case 'queued':
      adoptLiveTurn()
      return
    case 'userPersisted':
      adoptLiveTurn()
      applyUserPersisted(event.messageId, event.opener)
      return
    case 'assistantStarted':
      adoptLiveTurn()
      openRound()
      return
    case 'textDelta':
      adoptLiveTurn()
      applyTextDelta(event.text)
      return
    case 'reasoningTick':
      adoptLiveTurn()
      applyThinking()
      return
    case 'proposalReady':
      // Staged, not shown: a big rename arrives as a run of plans, and the review opens over
      // all of them when the turn ends. See `ask-cmdr-rename-review.svelte.ts`.
      stageRenameProposal(event.proposal)
      return
    case 'done':
      applyDone(event.messageId, event.turn)
      return
    case 'failed':
      applyFailed(event.kind, event.detail, event.managed, event.turn)
      return
    case 'stopped':
      // Stopped from elsewhere (the rail's own Stop settles through `settlePendingStop`).
      endTurn(event.turn)
      return
    case 'modelChanged':
      insertBeforeCurrentTurn({ kind: 'modelChange', model: event.model })
      return
    case 'chatMemoryChanged':
      insertBeforeCurrentTurn({ kind: 'chatMemoryChange', chatMemoryTokens: event.chatMemoryTokens })
      return
    case 'discarded':
      applyDiscarded()
      return
    default:
      handleLineContextOrSpendEvent(event)
  }
}

/** The events about a round's tool lines, the two that report on the CONTEXT (what the
 * assembly set aside, and what it cost), the meter's per-call nudge, the spend pause's two
 * (the turn stopped between rounds to ask, or it runs on), and a busy provider's retry. Split out
 * so `applyStreamEvent` stays under the complexity ceiling and both halves stay exhaustive. */
function handleLineContextOrSpendEvent(
  event: Extract<
    TurnEvent,
    {
      type:
        | 'toolCallStarted'
        | 'toolCallsResolved'
        | 'toolCallFinished'
        | 'contextTrimmed'
        | 'contextUsage'
        | 'costMetered'
        | 'spendPaused'
        | 'spendResumed'
        | 'providerBusyRetrying'
    }
  >,
): void {
  switch (event.type) {
    case 'toolCallStarted':
      adoptLiveTurn()
      applyToolStarted(event.callId, event.tool)
      return
    case 'toolCallsResolved':
      adoptLiveTurn()
      resolveRound(ensureAssistant(), event.messageId, event.calls)
      resetProgressWatchdog()
      return
    case 'toolCallFinished':
      adoptLiveTurn()
      applyToolFinished({ messageId: event.messageId, callId: event.callId }, event.outcome, event.subject)
      resetProgressWatchdog()
      return
    case 'contextTrimmed':
      applyContextTrimmed(event.elidedResults)
      return
    case 'contextUsage':
      applyContextUsage(event.estimatedTokens, event.budgetTokens, event.elidedResults)
      return
    case 'costMetered':
      // The footer re-reads the meter (the one source of the total) on each bump.
      askCmdrState.costRevision += 1
      return
    case 'spendPaused':
      adoptLiveTurn()
      applySpendPaused(event.question)
      return
    case 'spendResumed':
      askCmdrState.spendQuestion = null
      resetProgressWatchdog()
      return
    case 'providerBusyRetrying':
      adoptLiveTurn()
      applyProviderBusy(event.attempt, event.attempts)
  }
}

/**
 * Take an event as proof this thread's turn is running.
 *
 * The rail sets `streaming` itself when the user presses Send, so this only bites when it
 * DIDN'T: a reload mid-answer, or opening a thread a wake is still thinking in. Neither
 * replays `assistantStarted`, so any live event has to be the signal.
 */
function adoptLiveTurn(): void {
  if (askCmdrState.streaming) return
  askCmdrState.streaming = true
  resetProgressWatchdog()
}

/** Record what one call's prompt cost, for the footer gauge. Each completed call reports its own
 * whole assembly, so this is a straight replace rather than an accumulation. */
function applyContextUsage(estimatedTokens: number, budgetTokens: number, elidedResults: number): void {
  askCmdrState.contextUsage = { estimatedTokens, budgetTokens, elidedResults }
}

/** Show that the budget pushed older lookups out of this turn's context. It goes before the
 * streaming bubble, where the drop happened. */
function applyContextTrimmed(elidedResults: number): void {
  insertAboveBubble({ kind: 'contextTrimmed', count: elidedResults })
}

/** Where an opener's row lands: the user bubble typed for its turn, and the turn's bubble. */
interface OpenerTargets {
  typed: TypedOpener | null
  bubble: AssistantItem | null
}

/**
 * The opener persisted: the user bubble this rail typed for the turn gets its id, and the turn's
 * bubble its turn identity. A turn nobody typed here (a wake, a rejected sweep's follow-up, a
 * send from before a reload) has no such bubble, so its opener goes in above the turn's bubble,
 * unless the thread already shows it. The running turn's targets are the live ones; a stopped
 * turn passes its own.
 */
function applyUserPersisted(messageId: number, opener: MessageView, targets?: OpenerTargets): void {
  const { typed, bubble } = targets ?? { typed: typedOpener, bubble: streamingAssistant() }
  if (!targets) typedOpener = null
  const messages = askCmdrState.messages
  const items = storeCard(messageId, opener)
  if (typed && messages.includes(typed)) {
    typed.id = messageId
    // A card this rail wasn't showing.
    messages.splice(messages.indexOf(typed), 0, ...items.filter((item) => item.kind === 'aboutCard'))
  } else if (!messages.some((item) => openerId(item) === messageId)) {
    const at = bubble ? messages.indexOf(bubble) : -1
    if (at !== -1) messages.splice(at, 0, ...items)
    // A stopped turn with no bubble on screen has no place to show it; a reload will.
    else if (!targets) messages.push(...items)
  }
  if (bubble) bubble.turnId = messageId
}

/** What the stored opener adds to the thread, minus a card already on screen: that one takes the row's
 * id, since this message is the one that carried it. */
function storeCard(messageId: number, opener: MessageView): RailMessage[] {
  const items = openerItems(opener)
  const shown = unstoredCard()
  if (!shown || !items.some((item) => item.kind === 'aboutCard')) return items
  shown.id = messageId
  return items.filter((item) => item.kind !== 'aboutCard')
}

/** The row id of an item that can open a turn, `null` for every other kind. */
function openerId(item: RailMessage): number | null {
  return item.kind === 'user' || item.kind === 'wakeDigest' || item.kind === 'proposalDecisions' ? item.id : null
}

/** Into the current round even when its calls already started: the wire may interleave a
 * round's text and its `toolCallStarted`s, but the stored row holds the text first, and so does
 * the round. */
function applyTextDelta(text: string): void {
  openRound().text += text
  const assistant = ensureAssistant()
  assistant.thinking = false
  assistant.stalled = false
  assistant.busy = undefined
  resetProgressWatchdog()
}

function applyThinking(): void {
  openRound()
  const assistant = ensureAssistant()
  assistant.thinking = true
  assistant.busy = undefined
}

/** Idempotent per call within its round: a repeated line crashes the whole window (Svelte's
 * `each_key_duplicate`, ERR-FRMAR). */
function applyToolStarted(callId: string, tool: string): void {
  const round = openRound()
  ensureAssistant().busy = undefined
  if (!round.calls.some((candidate) => candidate.callId === callId)) {
    round.calls.push({ callId, tool, running: true, subject: null, outcome: null, repeatOf: null })
  }
  resetProgressWatchdog()
}

function applyDone(messageId: number, stats: TurnStats | null): void {
  const assistant = streamingAssistant()
  if (assistant) stampAnswer(assistant, messageId)
  endTurn(stats)
}

function applyFailed(
  kind: AskCmdrErrorKind,
  detail: string | null,
  managed: ManagedAiRefusal | null = null,
  stats: TurnStats | null = null,
): void {
  endTurn(stats)
  // A turn that reached a per-answer limit says so in its own bubble, named and valued from its
  // stats (`AskCmdrLimitNotice`), the way a reload shows it too; a second, vaguer line under it
  // (`budgetExhausted`, `repeatedToolCall`, a stall's `timeout`) would only repeat it.
  if (stats?.limit) return
  askCmdrState.messages.push({
    kind: 'error',
    errorKind: kind,
    detail: detail ?? undefined,
    managed: managed ?? undefined,
    provider: NAMES_THE_PROVIDER.has(kind) ? namedCloudProvider() : undefined,
  })
}

/** The failure kinds whose line names the provider, so the limit or the overload reads as the
 * provider's, not Cmdr's. */
const NAMES_THE_PROVIDER: ReadonlySet<AskCmdrErrorKind> = new Set(['requestTooLarge', 'modelNotInPlan', 'providerBusy'])

/** The brand name of the cloud provider Ask Cmdr talks to, or `undefined` for a local server or a
 * custom endpoint (whose preset name, "Custom", names nothing). */
function namedCloudProvider(): string | undefined {
  if (getSetting('ai.provider') !== 'cloud') return undefined
  const providerId = getSetting('ai.cloudProvider')
  if (providerId === 'custom') return undefined
  return getCloudProvider(providerId)?.name
}

/**
 * The running turn ended: settle its bubble with what it spent, leave the working state, and
 * show what it staged. Every terminal the rail didn't stop itself ends here, a `stopped` included
 * (the status corner stopping a wake), so a turn stopped elsewhere never lingers until the
 * watchdog calls it a timeout.
 */
function endTurn(stats: TurnStats | null): void {
  liveRun = null
  askCmdrState.spendQuestion = null
  const assistant = streamingAssistant()
  if (assistant) {
    assistant.stats = stats
    settleAssistant(assistant)
    // The answer is in: the turn's groups close, or keep what they show, per the setting.
    settleTurnGroups(assistant)
  }
  askCmdrState.streaming = false
  clearProgressWatchdog()
  // The turn boundary is what makes a job's batches ONE review, and whatever got staged before
  // a failure or a stop is real and still the user's to answer.
  openStagedRenameReview()
}

/**
 * The thread the rail is showing was deleted under it: a wake looked, found nothing worth
 * raising, and took its thread with it. There is nothing left to re-read, so the rail steps
 * off it into an empty chat rather than showing a thread that no longer exists.
 */
function applyDiscarded(): void {
  leaveChat()
  askCmdrState.conversationId = null
  askCmdrState.messages = []
  askCmdrState.messageTotal = 0
  askCmdrState.historyCount = 0
  askCmdrState.contextUsage = null
  askCmdrState.longChatDismissedAt = null
  askCmdrState.streaming = false
  askCmdrState.spendQuestion = null
  clearProgressWatchdog()
  // There is no thread left to review against, so this turn's plans go back rather than
  // opening a dialog for a conversation that no longer exists.
  discardStagedRenameProposals()
}

function resetProgressWatchdog(): void {
  clearProgressWatchdog()
  if (!askCmdrState.streaming) return
  stallTimer = setTimeout(() => {
    const assistant = streamingAssistant()
    if (assistant?.streaming) assistant.stalled = true
  }, STALL_AFTER_MS)
  stopTimer = setTimeout(() => {
    if (!askCmdrState.streaming) return
    stopStreaming()
    askCmdrState.messages.push({ kind: 'error', errorKind: 'timeout' })
  }, STOP_AFTER_MS)
}

function clearProgressWatchdog(): void {
  if (stallTimer) clearTimeout(stallTimer)
  if (stopTimer) clearTimeout(stopTimer)
  stallTimer = null
  stopTimer = null
}

/** A timeline line about something that changed between the previous turn and this one (the
 * model, the chat memory size), so it belongs BEFORE this turn's user bubble — which is
 * already rendered optimistically, and before the card that bubble's message carries. */
function insertBeforeCurrentTurn(item: RailMessage): void {
  let lastUserIndex = askCmdrState.messages.findLastIndex((m) => m.kind === 'user')
  if (lastUserIndex > 0 && askCmdrState.messages[lastUserIndex - 1].kind === 'aboutCard') lastUserIndex--
  if (lastUserIndex >= 0) askCmdrState.messages.splice(lastUserIndex, 0, item)
  else askCmdrState.messages.push(item)
}
