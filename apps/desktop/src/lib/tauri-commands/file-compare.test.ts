/**
 * The compare window's IPC wrappers: each forwards its arguments to the typed command, hands back
 * the data on success, and turns a refusal into an `Error` carrying the typed `compareError`,
 * which `asCompareError` reads back.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { CompareError } from '#lib/ipc/bindings.js'

const { commands, listen, progressFor } = vi.hoisted(() => {
  const listen = vi.fn(() => Promise.resolve(() => undefined))
  return {
    commands: {
      compareOpen: vi.fn(),
      compareGetLines: vi.fn(),
      compareGetSegments: vi.fn(),
      compareSetView: vi.fn(),
      compareGetBytePair: vi.fn(),
      compareFindChange: vi.fn(),
      compareRowOfLine: vi.fn(),
      compareClose: vi.fn(),
    },
    listen,
    progressFor: vi.fn(() => ({ listen })),
  }
})

vi.mock('#lib/ipc/bindings.js', () => ({ commands, events: { compareOpenProgress: progressFor } }))

import {
  asCompareError,
  compareClose,
  compareFindChange,
  compareGetBytePair,
  compareGetLines,
  compareGetSegments,
  compareOpen,
  compareRowOfLine,
  compareSetView,
  DEFAULT_COMPARE_VIEW,
  onCompareOpenProgress,
} from './file-compare'

const ok = <T>(data: T) => Promise.resolve({ status: 'ok' as const, data })
const refused = (error: CompareError) => Promise.resolve({ status: 'error' as const, error })
const sessionGone: CompareError = { kind: 'sessionNotFound', sessionId: 'test_session_1' }

beforeEach(() => {
  for (const command of Object.values(commands)) command.mockReset()
})

/** Every wrapper, called with sample arguments, and the command it forwards to with what it should pass. */
const wrappers = [
  {
    name: 'compareOpen',
    call: () =>
      compareOpen(
        'compare-1-1',
        { path: '/test/a.txt', volumeId: 'root' },
        { path: '/test/b.txt', volumeId: 'v2' },
        'auto',
        DEFAULT_COMPARE_VIEW,
      ),
    args: ['compare-1-1', '/test/a.txt', 'root', '/test/b.txt', 'v2', 'auto', DEFAULT_COMPARE_VIEW],
  },
  { name: 'compareGetLines', call: () => compareGetLines('s1', 'left', 10, 20), args: ['s1', 'left', 10, 20] },
  {
    name: 'compareGetSegments',
    call: () => compareGetSegments('s1', 'aligned', 0, 50),
    args: ['s1', 'aligned', 0, 50],
  },
  {
    name: 'compareSetView',
    call: () => compareSetView('s1', DEFAULT_COMPARE_VIEW),
    args: ['s1', DEFAULT_COMPARE_VIEW],
  },
  { name: 'compareGetBytePair', call: () => compareGetBytePair('s1', 64, 128), args: ['s1', 64, 128] },
  {
    name: 'compareFindChange',
    call: () => compareFindChange('s1', 'left', 3, true, false),
    args: ['s1', 'left', 3, true, false],
  },
  { name: 'compareRowOfLine', call: () => compareRowOfLine('s1', 'right', 42), args: ['s1', 'right', 42] },
] as const

describe('compare wrappers', () => {
  it.each(wrappers)('$name forwards its arguments and returns the data', async ({ name, call, args }) => {
    commands[name].mockReturnValue(ok({ answer: name }))

    await expect(call()).resolves.toEqual({ answer: name })
    expect(commands[name]).toHaveBeenCalledWith(...args)
  })

  it.each(wrappers)('$name throws the typed refusal', async ({ name, call }) => {
    commands[name].mockReturnValue(refused(sessionGone))

    const error = await call().then(
      () => null,
      (e: unknown) => e,
    )
    expect(error).toBeInstanceOf(Error)
    expect(asCompareError(error)).toEqual(sessionGone)
  })

  it('closes a session, and throws when the backend refuses', async () => {
    commands.compareClose.mockReturnValueOnce(ok(null)).mockReturnValueOnce(refused(sessionGone))

    await expect(compareClose('s1')).resolves.toBeUndefined()
    expect(commands.compareClose).toHaveBeenCalledWith('s1')
    await expect(compareClose('s1')).rejects.toMatchObject({ compareError: sessionGone })
  })
})

describe('asCompareError', () => {
  it('reads the refusal off a thrown compare error, and nothing off anything else', () => {
    expect(asCompareError(Object.assign(new Error('x'), { compareError: sessionGone }))).toEqual(sessionGone)
    expect(asCompareError(new Error('plain'))).toBeNull()
    expect(asCompareError(null)).toBeNull()
    expect(asCompareError('a string')).toBeNull()
    expect(asCompareError({ compareError: 'not an object' })).toBeNull()
    expect(asCompareError({ compareError: { noKind: true } })).toBeNull()
  })
})

describe('onCompareOpenProgress', () => {
  it('listens on the given window and hands each payload over', async () => {
    const handler = vi.fn()
    const window = { label: 'compare-1-1' }

    await onCompareOpenProgress(window as never, handler)

    expect(progressFor).toHaveBeenCalledWith(window)
    const listener = (listen.mock.calls[0] as unknown as [(event: { payload: unknown }) => void])[0]
    listener({ payload: { stage: 'diffing' } })
    expect(handler).toHaveBeenCalledWith({ stage: 'diffing' })
  })
})
