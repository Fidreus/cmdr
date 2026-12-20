/**
 * Background mode's IPC wrappers. None of them may throw: the callers are a close sheet, a mount
 * step, and a settings switch, and each has a safe reading of "the backend didn't answer".
 */

import { describe, it, expect, vi, beforeEach } from 'vitest'

const { warn, debug, listen } = vi.hoisted(() => ({
  warn: vi.fn(),
  debug: vi.fn(),
  listen: vi.fn(),
}))

vi.mock('#lib/ipc/bindings.js', () => ({
  commands: {
    backgroundCloseSheetShown: vi.fn(),
    backgroundCloseSheetAnswered: vi.fn(),
    backgroundMainReady: vi.fn(),
    getOpenAtLogin: vi.fn(),
    setOpenAtLogin: vi.fn(),
  },
  events: {
    backgroundCloseAsked: { listen },
  },
}))
vi.mock('#lib/logging/logger.js', () => ({
  getAppLogger: () => ({ warn, debug, info: vi.fn(), error: vi.fn() }),
}))

import { commands } from '#lib/ipc/bindings.js'
import {
  backgroundCloseSheetAnswered,
  backgroundCloseSheetShown,
  backgroundMainReady,
  getOpenAtLogin,
  onBackgroundCloseAsked,
  setOpenAtLogin,
} from './background'

beforeEach(() => {
  vi.clearAllMocks()
})

describe('onBackgroundCloseAsked', () => {
  it('calls the handler on each ask and hands back the unlisten', async () => {
    const stop = vi.fn()
    let fire: (() => void) | undefined
    listen.mockImplementationOnce((cb: () => void) => {
      fire = cb
      return Promise.resolve(stop)
    })
    const handler = vi.fn()

    const unlisten = await onBackgroundCloseAsked(handler)
    fire?.()
    fire?.()

    expect(handler).toHaveBeenCalledTimes(2)
    expect(unlisten).toBe(stop)
  })
})

describe('backgroundCloseSheetShown', () => {
  it('tells the backend the sheet is up', async () => {
    vi.mocked(commands.backgroundCloseSheetShown).mockResolvedValueOnce(undefined)

    await backgroundCloseSheetShown()

    expect(commands.backgroundCloseSheetShown).toHaveBeenCalledOnce()
    expect(warn).not.toHaveBeenCalled()
  })

  /** The backend's two-second timer still closes the window, so a lost note is only logged. */
  it('logs a lost note rather than throwing', async () => {
    vi.mocked(commands.backgroundCloseSheetShown).mockRejectedValueOnce(new Error('IPC down'))

    await expect(backgroundCloseSheetShown()).resolves.toBeUndefined()
    expect(warn).toHaveBeenCalledOnce()
  })
})

describe('backgroundCloseSheetAnswered', () => {
  it.each([true, false])('sends quit=%s through', async (quit) => {
    vi.mocked(commands.backgroundCloseSheetAnswered).mockResolvedValueOnce(undefined)

    await backgroundCloseSheetAnswered(quit)

    expect(commands.backgroundCloseSheetAnswered).toHaveBeenCalledWith(quit)
    expect(warn).not.toHaveBeenCalled()
  })

  it('logs a lost answer rather than throwing', async () => {
    vi.mocked(commands.backgroundCloseSheetAnswered).mockRejectedValueOnce(new Error('IPC down'))

    await expect(backgroundCloseSheetAnswered(true)).resolves.toBeUndefined()
    expect(warn).toHaveBeenCalledOnce()
  })
})

describe('backgroundMainReady', () => {
  it('tells the backend the window is ready', async () => {
    vi.mocked(commands.backgroundMainReady).mockResolvedValueOnce(undefined)

    await backgroundMainReady()

    expect(commands.backgroundMainReady).toHaveBeenCalledOnce()
    expect(debug).not.toHaveBeenCalled()
  })

  /** Harmless on a first launch, so it only reaches the debug log. */
  it('logs a failure at debug level rather than throwing', async () => {
    vi.mocked(commands.backgroundMainReady).mockRejectedValueOnce(new Error('IPC down'))

    await expect(backgroundMainReady()).resolves.toBeUndefined()
    expect(debug).toHaveBeenCalledOnce()
    expect(warn).not.toHaveBeenCalled()
  })
})

describe('getOpenAtLogin', () => {
  it('passes the OS answer straight through', async () => {
    vi.mocked(commands.getOpenAtLogin).mockResolvedValueOnce('on')

    expect(await getOpenAtLogin()).toBe('on')
  })

  it('reads an unreachable backend as unavailable, which greys the switch', async () => {
    vi.mocked(commands.getOpenAtLogin).mockRejectedValueOnce(new Error('IPC down'))

    expect(await getOpenAtLogin()).toBe('unavailable')
    expect(warn).toHaveBeenCalledOnce()
  })
})

describe('setOpenAtLogin', () => {
  it('sends the wish and answers the state the OS reports afterward', async () => {
    vi.mocked(commands.setOpenAtLogin).mockResolvedValueOnce({ status: 'ok', data: 'on' })

    expect(await setOpenAtLogin(true)).toBe('on')
    expect(commands.setOpenAtLogin).toHaveBeenCalledWith(true)
  })

  it('answers null when the OS refuses, so the caller re-reads', async () => {
    vi.mocked(commands.setOpenAtLogin).mockResolvedValueOnce({ status: 'error', error: 'nope' })

    expect(await setOpenAtLogin(false)).toBeNull()
    expect(warn).toHaveBeenCalledOnce()
  })

  it('answers null when the backend throws', async () => {
    vi.mocked(commands.setOpenAtLogin).mockRejectedValueOnce(new Error('IPC down'))

    expect(await setOpenAtLogin(true)).toBeNull()
    expect(warn).toHaveBeenCalledOnce()
  })
})
