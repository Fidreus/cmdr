/**
 * Where a session holds the engine's comparison of a parked clash: which word it
 * keeps, and what "Try again" does before the backend has answered. What the
 * prompt makes of it is pinned in `../transfer/TransferConflictDialog.compare.svelte.test.ts`.
 */

import { describe, it, expect, vi, beforeEach } from 'vitest'
import type { ConflictCompareVerdict } from '#lib/ipc/bindings.js'

const { retryConflictCompare } = vi.hoisted(() => ({
  retryConflictCompare: vi.fn<(operationId: string, conflictId: number) => Promise<boolean>>(),
}))
vi.mock('#lib/tauri-commands/index.js', () => ({ retryConflictCompare }))

import { createConflictCompareState } from './operation-session-compare.svelte'

const unreadable: ConflictCompareVerdict = { type: 'unreadable', side: 'destination' }

function progress(conflictId: number, bytesCompared: number) {
  return { operationId: 'a', conflictId, bytesCompared, totalBytes: 100 }
}

function compared(conflictId: number, verdict: ConflictCompareVerdict) {
  return { operationId: 'a', conflictId, verdict }
}

/** A promise and its resolver, so a test decides when the backend answers. */
function deferred(): { promise: Promise<boolean>; resolve: (started: boolean) => void } {
  let resolve!: (started: boolean) => void
  const promise = new Promise<boolean>((r) => {
    resolve = r
  })
  return { promise, resolve }
}

beforeEach(() => {
  retryConflictCompare.mockReset()
  retryConflictCompare.mockResolvedValue(true)
})

describe('what it holds', () => {
  it('follows a comparison from its progress to its verdict, naming the clash', () => {
    const state = createConflictCompareState('a')
    expect(state.status).toBeNull()
    state.applyProgress(progress(1, 40))
    expect(state.status).toEqual({ conflictId: 1, bytesCompared: 40, totalBytes: 100, verdict: null })
    state.applyCompared(compared(1, { type: 'same' }))
    expect(state.status).toMatchObject({ conflictId: 1, verdict: { type: 'same' } })
  })

  it('drops a late word about an older clash', () => {
    const state = createConflictCompareState('a')
    state.applyProgress(progress(2, 10))
    state.applyCompared(compared(1, { type: 'same' }))
    expect(state.status).toMatchObject({ conflictId: 2, verdict: null })
  })
})

describe('comparing again', () => {
  it('shows as comparing before the backend has answered, and names the operation and the clash', () => {
    const state = createConflictCompareState('a')
    state.applyCompared(compared(3, unreadable))
    void state.retry(3)
    expect(state.status).toMatchObject({ conflictId: 3, verdict: null })
    expect(retryConflictCompare).toHaveBeenCalledExactlyOnceWith('a', 3)
  })

  it('sends one request for a second press', async () => {
    const state = createConflictCompareState('a')
    state.applyCompared(compared(1, unreadable))
    const first = state.retry(1)
    expect(await state.retry(1)).toBe(false)
    expect(await first).toBe(true)
    expect(retryConflictCompare).toHaveBeenCalledTimes(1)
  })

  it.each([
    ['refuses', () => Promise.resolve(false)],
    ['can’t be reached', () => Promise.reject(new Error('no backend'))],
  ])('falls back to the verdict when the backend %s', async (_name, answer) => {
    retryConflictCompare.mockImplementation(answer)
    const state = createConflictCompareState('a')
    state.applyCompared(compared(1, unreadable))
    expect(await state.retry(1)).toBe(false)
    expect(state.status).toMatchObject({ verdict: unreadable })
  })

  it('keeps what an event said while the refusal was on its way', async () => {
    const answer = deferred()
    retryConflictCompare.mockReturnValue(answer.promise)
    const state = createConflictCompareState('a')
    state.applyCompared(compared(1, unreadable))
    const retried = state.retry(1)
    state.applyCompared(compared(1, { type: 'differs' }))
    answer.resolve(false)
    await retried
    expect(state.status).toMatchObject({ verdict: { type: 'differs' } })
  })

  it.each<[string, number, ConflictCompareVerdict]>([
    ['a verdict that stands', 1, { type: 'same' }],
    ['another clash', 2, unreadable],
  ])('sends nothing for %s', async (_name, conflictId, verdict) => {
    const state = createConflictCompareState('a')
    state.applyCompared(compared(conflictId, verdict))
    expect(await state.retry(1)).toBe(false)
    expect(retryConflictCompare).not.toHaveBeenCalled()
  })
})
