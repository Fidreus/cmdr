/**
 * A chat continued from the "Tell me about this" card: the card stays on screen from the handoff to the stored row, the
 * first message carries it exactly once, and no refusal costs the person the card or their words.
 */

import { beforeEach, describe, expect, it, vi } from 'vitest'
import type {
  AskCmdrErrorKind,
  AskCmdrSendOutcome,
  AskCmdrStreamEvent,
  ConversationDetailView,
  MessageView,
} from '#lib/tauri-commands/index.js'
import type { CancelOutcomeView } from '#lib/ipc/bindings.js'

type Send = (c: number | null, t: string, a: unknown[], d: string[], h: string | null) => Promise<AskCmdrSendOutcome>
const sendMock = vi.fn<Send>()
const cancelMock = vi.fn<(id: number) => Promise<CancelOutcomeView>>()
const getMock = vi.fn<(id: number) => Promise<ConversationDetailView | null>>()
const listMock = vi.fn(() => Promise.resolve([{ id: 77 }]))

vi.mock('#lib/tauri-commands/index.js', () => ({
  sendAskCmdrMessage: (...args: Parameters<Send>) => sendMock(...args),
  cancelAskCmdr: (id: number) => cancelMock(id),
  listAskCmdrConversations: () => listMock(),
  getAskCmdrConversation: (id: number) => getMock(id),
  recordAskCmdrSlotChange: vi.fn(() => Promise.resolve([])),
}))
vi.mock('#lib/app-status-store.js', () => ({ saveAppStatus: vi.fn() }))
vi.mock('#lib/logging/logger.js', () => ({
  getAppLogger: () => ({ warn: vi.fn(), info: vi.fn(), debug: vi.fn(), error: vi.fn() }),
}))
vi.mock('#lib/file-explorer/pane/explorer-state.svelte.js', () => ({ explorerState: { setRailFocused: vi.fn() } }))
vi.mock('./rail-window', () => ({
  growMainWindowForRail: vi.fn(() => Promise.resolve()),
  shrinkMainWindowForRail: vi.fn(() => Promise.resolve()),
}))
vi.mock('./ask-cmdr-gate.svelte', () => ({ refreshRailGate: vi.fn(() => Promise.resolve('chat')) }))

import {
  askCmdrState,
  continueWithoutCard,
  ensureThreadLoaded,
  newChat,
  openNewChat,
  openNewChatFromCard,
  openNewChatWith,
  sendMessage,
  stopStreaming,
  switchToThread,
} from './ask-cmdr-trigger.svelte'
import { buildRailMessages } from './ask-cmdr-history'
import { handleTurnEvent, resetTurnBookkeeping } from './ask-cmdr-stream.svelte'
import { handedCard } from './ask-cmdr-about-card-fixture'

const THREAD = 4
const card = handedCard()
const handOff = { handoffId: 'handoff-1', card }

const accepted: AskCmdrSendOutcome = { accepted: true, conversationId: THREAD, run: 1 }
const refused = (kind: AskCmdrErrorKind): AskCmdrSendOutcome => ({ accepted: false, kind, detail: null, managed: null })

async function flush(): Promise<void> {
  for (let i = 0; i < 6; i++) await Promise.resolve()
}

function fire(event: AskCmdrStreamEvent, run: number | null = null): void {
  handleTurnEvent({ conversationId: THREAD, run, event })
}

function openerRow(id: number, text: string): MessageView {
  return {
    id,
    seq: 1,
    role: 'user',
    blocks: [
      { type: 'aboutCard', card },
      { type: 'text', text },
    ],
    createdAt: 0,
    turnId: id,
    duringTurn: false,
    turnStats: null,
  } as MessageView
}

function detail(messages: MessageView[]): ConversationDetailView {
  return {
    conversation: { id: THREAD, title: 't', createdAt: 0, updatedAt: 0, archived: false, origin: null },
    totalMessages: messages.length,
    messages,
    turnInFlightSinceSeq: null,
    turnInFlightRun: null,
    spendQuestion: null,
    lastContextUsage: null,
  } as unknown as ConversationDetailView
}

const kinds = (): string[] => askCmdrState.messages.map((item) => item.kind)
const handoffsSent = (): (string | null)[] => sendMock.mock.calls.map((call) => call[4])

beforeEach(() => {
  newChat()
  resetTurnBookkeeping()
  askCmdrState.open = false
  askCmdrState.returnedText = null
  sendMock.mockReset().mockResolvedValue(accepted)
  cancelMock.mockReset().mockResolvedValue({ tripped: 1, live: 1 })
  getMock.mockReset().mockResolvedValue(null)
  listMock.mockClear()
})

describe('opening a chat on a card', () => {
  it('shows the card in a fresh chat with nothing sent, staged, or typed, and never loads a thread over it', async () => {
    askCmdrState.conversationId = 9
    askCmdrState.attachments = [{ path: '/old', kind: 'file' }]
    const focusBefore = askCmdrState.composerFocusRequest
    openNewChatFromCard(handOff)
    await flush()
    await ensureThreadLoaded()
    expect(askCmdrState.open).toBe(true)
    expect(askCmdrState.conversationId).toBeNull()
    expect(askCmdrState.messages).toEqual([{ kind: 'aboutCard', id: null, card }])
    expect(askCmdrState.attachments).toEqual([])
    expect(askCmdrState.returnedText).toBeNull()
    expect(askCmdrState.composerFocusRequest).toBe(focusBefore + 1)
    expect(sendMock).not.toHaveBeenCalled()
    expect(listMock).not.toHaveBeenCalled()
  })

  it('drops an unsent card on New chat and on opening another thread', async () => {
    openNewChatFromCard(handOff)
    openNewChat()
    sendMessage('something else')
    expect(kinds()).toEqual(['user'])

    newChat()
    openNewChatFromCard(handOff)
    getMock.mockResolvedValue(detail([]))
    await switchToThread(THREAD)
    expect(kinds()).toEqual([])
    sendMessage('in the other thread')
    expect(handoffsSent()).toEqual([null, null])
  })
})

describe('the first message', () => {
  it('carries the card once: the next one goes into the thread with no id', async () => {
    openNewChatFromCard(handOff)
    sendMessage('Can I delete it?')
    await flush()
    fire({ type: 'userPersisted', messageId: 10, seq: 1, opener: openerRow(10, 'Can I delete it?') })
    fire({ type: 'stopped', turn: null })
    sendMessage('And why?')
    expect(sendMock.mock.calls.map(([thread, , , , id]) => [thread, id])).toEqual([
      [null, 'handoff-1'],
      [THREAD, null],
    ])
  })

  it('reads the same live as after a reload', async () => {
    openNewChatFromCard(handOff)
    sendMessage('Can I delete it?')
    await flush()
    const opener = openerRow(10, 'Can I delete it?')
    fire({ type: 'userPersisted', messageId: 10, seq: 1, opener })
    expect(askCmdrState.messages).toEqual(buildRailMessages(detail([opener])))
    expect(kinds()).toEqual(['aboutCard', 'user'])
  })

  it.each(['askCmdrOff', 'localWindowTooSmall', 'provider'] as const)(
    'keeps the card, its id, and the text when the backend refuses with %s',
    async (kind) => {
      openNewChatFromCard(handOff)
      sendMock.mockResolvedValueOnce(refused(kind))
      sendMessage('Can I delete it?')
      await flush()
      expect(kinds()).toEqual(['aboutCard', 'user', 'error'])
      expect(askCmdrState.messages[1]).toMatchObject({ text: 'Can I delete it?' })
      sendMessage('Again')
      expect(handoffsSent()).toEqual(['handoff-1', 'handoff-1'])
    },
  )

  it('keeps the card when the invoke itself breaks', async () => {
    openNewChatFromCard(handOff)
    sendMock.mockRejectedValueOnce(new Error('no such command'))
    sendMessage('Can I delete it?')
    await flush()
    sendMessage('Again')
    expect(kinds()[0]).toBe('aboutCard')
    expect(handoffsSent()).toEqual(['handoff-1', 'handoff-1'])
  })

  it('a Stop before the answer holds the next send, so it lands in the thread that has the card', async () => {
    let answer: (outcome: AskCmdrSendOutcome) => void = () => {}
    sendMock.mockReturnValueOnce(new Promise((resolve) => (answer = resolve)))
    openNewChatFromCard(handOff)
    sendMessage('first')
    stopStreaming()
    sendMessage('second, too early')
    expect(sendMock).toHaveBeenCalledTimes(1)
    answer(accepted)
    await flush()
    sendMessage('second')
    expect(sendMock).toHaveBeenLastCalledWith(THREAD, 'second', [], [], null)
  })
})

describe('a first turn that stored nothing', () => {
  async function failedFirstTurn(): Promise<void> {
    openNewChatFromCard(handOff)
    sendMessage('first')
    await flush()
    fire({ type: 'failed', kind: 'rateLimited', detail: null, managed: null, turn: null })
  }

  it('keeps the card on screen, and the next message is the one that stores it', async () => {
    await failedFirstTurn()
    expect(kinds()).toEqual(['aboutCard', 'user', 'error'])
    sendMessage('second')
    fire({ type: 'userPersisted', messageId: 12, seq: 1, opener: openerRow(12, 'second') })
    expect(handoffsSent()).toEqual(['handoff-1', null])
    expect(askCmdrState.messages.filter((item) => item.kind === 'aboutCard')).toEqual([
      { kind: 'aboutCard', id: 12, card },
    ])
  })

  it('shows the card again when the person comes back to the thread', async () => {
    await failedFirstTurn()
    openNewChat()
    getMock.mockResolvedValue(detail([]))
    await switchToThread(THREAD)
    expect(askCmdrState.messages).toEqual([{ kind: 'aboutCard', id: null, card }])
  })

  it('a stored card the rail no longer knew about shows above the message that carried it', async () => {
    getMock.mockResolvedValue(detail([]))
    // A thread this window never saw the card of, as after a reload.
    getMock.mockResolvedValueOnce({ ...detail([]) })
    await switchToThread(500)
    sendMock.mockResolvedValueOnce({ accepted: true, conversationId: 500, run: 2 })
    sendMessage('second')
    await flush()
    handleTurnEvent({
      conversationId: 500,
      run: 2,
      event: { type: 'userPersisted', messageId: 12, seq: 1, opener: openerRow(12, 'second') },
    })
    expect(kinds()).toEqual(['aboutCard', 'user'])
  })
})

describe('a card Cmdr no longer has', () => {
  const chip = { path: '/Users/test_user_1/b.txt', kind: 'file' as const }

  async function goneCard(): Promise<void> {
    openNewChatFromCard(handOff)
    askCmdrState.attachments = [chip]
    sendMock.mockResolvedValueOnce(refused('aboutCardGone'))
    sendMessage('Can I delete it?')
    await flush()
  }

  it('hands the text and the chips back to the composer and says so once, however often it is tried', async () => {
    await goneCard()
    expect(kinds()).toEqual(['aboutCard', 'error'])
    expect(askCmdrState.returnedText).toBe('Can I delete it?')
    expect(askCmdrState.attachments).toEqual([chip])
    sendMock.mockResolvedValueOnce(refused('aboutCardGone'))
    sendMessage('Can I delete it?')
    await flush()
    expect(kinds()).toEqual(['aboutCard', 'error'])
    // ❌ Never a silent send without the card.
    expect(handoffsSent()).toEqual(['handoff-1', 'handoff-1'])
  })

  it('says so even when the person stopped the send first', async () => {
    openNewChatFromCard(handOff)
    sendMock.mockResolvedValueOnce(refused('aboutCardGone'))
    sendMessage('Can I delete it?')
    stopStreaming()
    await flush()
    expect(kinds()).toEqual(['aboutCard', 'error'])
    expect(askCmdrState.returnedText).toBe('Can I delete it?')
  })

  it('goes on without the card on the person’s word, the item attached instead', async () => {
    await goneCard()
    continueWithoutCard()
    expect(kinds()).toEqual([])
    expect(askCmdrState.attachments).toEqual([chip, { path: card.item.path, kind: 'file' }])
    sendMessage('Can I delete it?')
    expect(handoffsSent()).toEqual(['handoff-1', null])
  })
})

describe('a card with nothing to hand over', () => {
  it('opens a fresh chat with the item staged and the prompt box empty', () => {
    openNewChatWith([{ path: '/Users/test_user_1/a.dmg', kind: 'file' }])
    expect(askCmdrState.messages).toEqual([])
    expect(askCmdrState.attachments).toEqual([{ path: '/Users/test_user_1/a.dmg', kind: 'file' }])
    expect(askCmdrState.returnedText).toBeNull()
  })
})
