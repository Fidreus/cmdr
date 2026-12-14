/**
 * Tests for `createViewerByteSearch`, the Hex and Binary views' search: the query it sends
 * (hex or text, with the shared case choice), the typed refusal it words, polling the
 * offsets in, stepping through them, and stopping or closing. The IPC boundary is mocked.
 */

import { afterEach, beforeAll, afterAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushSync } from 'svelte'
import { _setLocaleForTests } from '#lib/intl/locale.js'

import { createViewerByteSearch } from './viewer-byte-search.svelte'

const { startMock, pollMock, cancelMock } = vi.hoisted(() => ({
  startMock: vi.fn(),
  pollMock: vi.fn(),
  cancelMock: vi.fn(() => Promise.resolve()),
}))

vi.mock('#lib/tauri-commands/index.js', () => ({
  viewerByteSearchStart: startMock,
  viewerByteSearchPoll: pollMock,
  viewerSearchCancel: cancelMock,
}))

beforeAll(() => {
  _setLocaleForTests('en-US')
})
afterAll(() => {
  _setLocaleForTests(null)
})

function poll(status: 'running' | 'done', newOffsets: number[], bytesScanned = 1000) {
  return {
    status: { status },
    newOffsets,
    totalMatchCount: newOffsets.length,
    totalBytes: 1000,
    bytesScanned,
    matchLimitReached: false,
  }
}

function setup(caseSensitive = true) {
  const revealOffset = vi.fn()
  const focusView = vi.fn()
  let caseChoice = caseSensitive
  const search = createViewerByteSearch({
    getSessionId: () => 'sess-1',
    getTotalBytes: () => 1000,
    getEncoding: () => 'utf16Le',
    encodingLabel: (encoding) => (encoding === 'utf16Le' ? 'UTF-16 LE' : encoding),
    getCaseSensitive: () => caseChoice,
    toggleCaseSensitive: () => {
      caseChoice = !caseChoice
    },
    revealOffset,
    focusView,
  })
  return { search, revealOffset, focusView }
}

/** Starts a search for `query` the way the bar does: open, type, let the debounce fire. */
async function typeQuery(search: ReturnType<typeof createViewerByteSearch>, query: string) {
  search.openSearch()
  search.searchQuery = query
  search.runDebounceEffect()
  await vi.advanceTimersByTimeAsync(100)
}

beforeEach(() => {
  vi.useFakeTimers()
  startMock.mockReset()
  startMock.mockResolvedValue({ kind: 'started', patternLength: 4 })
  pollMock.mockReset()
  pollMock.mockResolvedValue(poll('done', []))
  cancelMock.mockClear()
})

afterEach(() => {
  vi.useRealTimers()
})

describe('createViewerByteSearch', () => {
  it('sends hex by default, and text with the shared case choice once the toggle is off', async () => {
    const { search } = setup(false)
    await typeQuery(search, '50 4B 03 04')
    expect(startMock).toHaveBeenLastCalledWith('sess-1', { kind: 'hex', digits: '50 4B 03 04' })

    search.toggleHexInput()
    flushSync()
    search.runDebounceEffect()
    await vi.advanceTimersByTimeAsync(100)
    expect(startMock).toHaveBeenLastCalledWith('sess-1', { kind: 'text', text: '50 4B 03 04', caseSensitive: false })
  })

  it('names the encoding a text query is matched in', () => {
    const { search } = setup()
    expect(search.placeholder).toBe('Hex bytes, like 50 4B 03 04')
    search.toggleHexInput()
    expect(search.placeholder).toBe('Find UTF-16 LE text…')
  })

  it('polls the offsets in, jumps to the first, and steps through them both ways', async () => {
    const { search, revealOffset } = setup()
    pollMock.mockResolvedValueOnce(poll('running', [16, 4096], 500)).mockResolvedValueOnce(poll('done', [9000]))
    await typeQuery(search, '50 4B 03 04')
    await vi.advanceTimersByTimeAsync(100)
    expect(search.searchStatus).toBe('running')
    expect(search.searchProgress).toBe(0.5)
    expect(revealOffset).toHaveBeenLastCalledWith(16)
    await vi.advanceTimersByTimeAsync(100)
    expect(pollMock).toHaveBeenLastCalledWith('sess-1', 2)
    expect(search.searchMatches).toEqual([16, 4096, 9000])
    expect(search.searchStatus).toBe('done')
    expect(search.matches).toEqual({ offsets: [16, 4096, 9000], length: 4, current: 0 })

    search.findNext()
    expect(revealOffset).toHaveBeenLastCalledWith(4096)
    search.findPrev()
    search.findPrev()
    expect(search.currentMatchIndex).toBe(2)
    expect(revealOffset).toHaveBeenLastCalledWith(9000)
  })

  it('words a refused query from its typed problem and runs no poll', async () => {
    const { search } = setup()
    startMock.mockResolvedValue({ kind: 'refused', problem: { kind: 'notHexDigit', character: 'G' } })
    await typeQuery(search, '4G')
    await vi.advanceTimersByTimeAsync(300)
    expect(search.searchStatus).toBe('invalidQuery')
    expect(search.searchError).toBe('“G” isn’t a hex digit. Use 0–9 and A–F.')
    expect(pollMock).not.toHaveBeenCalled()

    startMock.mockResolvedValue({
      kind: 'refused',
      problem: { kind: 'unencodable', character: '€', encoding: 'utf16Le' },
    })
    search.searchQuery = 'a€'
    search.runDebounceEffect()
    await vi.advanceTimersByTimeAsync(100)
    expect(search.searchError).toBe('UTF-16 LE has no “€”')
  })

  it('treats a hex query of only spaces as nothing typed', async () => {
    const { search } = setup()
    await typeQuery(search, '   ')
    expect(startMock).not.toHaveBeenCalled()
  })

  it('keeps the matches when stopped, and forgets them when closed', async () => {
    const { search, focusView } = setup()
    pollMock.mockResolvedValue(poll('running', [16], 100))
    await typeQuery(search, '50 4B')
    await vi.advanceTimersByTimeAsync(100)

    search.stopSearch()
    expect(cancelMock).toHaveBeenCalledWith('sess-1')
    expect(search.searchStatus).toBe('cancelled')
    expect(search.searchMatches).toEqual([16])
    await vi.advanceTimersByTimeAsync(300)
    expect(search.searchStatus).toBe('cancelled')

    search.closeSearch()
    expect(focusView).toHaveBeenCalledOnce()
    expect(search.searchVisible).toBe(false)
    expect(search.searchMatches).toEqual([])
    expect(search.matches).toBeNull()
  })

  it('drops the answer to a search the person already moved past', async () => {
    const { search } = setup()
    let answerFirst: (value: unknown) => void = () => {}
    startMock.mockImplementationOnce(() => new Promise((resolve) => (answerFirst = resolve)))
    await typeQuery(search, '50')
    search.searchQuery = '50 4B'
    search.runDebounceEffect()
    await vi.advanceTimersByTimeAsync(100)
    answerFirst({ kind: 'refused', problem: { kind: 'oddDigitCount' } })
    await vi.advanceTimersByTimeAsync(0)
    expect(search.searchStatus).not.toBe('invalidQuery')
  })
})
