/**
 * The F-key wrappers, which turn a backend that isn't answering into a quiet
 * answer: the callers are a startup gate and the settings applier, and neither
 * has anywhere to put an exception.
 */

import { describe, it, expect, vi, beforeEach } from 'vitest'

vi.mock('#lib/ipc/bindings.js', () => ({
  commands: {
    getFunctionKeyMode: vi.fn(),
    setStandardFunctionKeys: vi.fn(),
  },
}))
vi.mock('#lib/logging/logger.js', () => ({
  getAppLogger: () => ({ warn: vi.fn(), info: vi.fn(), debug: vi.fn(), error: vi.fn() }),
}))

import { commands } from '#lib/ipc/bindings.js'
import { getFunctionKeyMode, setStandardFunctionKeys } from './function-keys'

beforeEach(() => {
  vi.clearAllMocks()
})

describe('getFunctionKeyMode', () => {
  it('passes the backend answer straight through', async () => {
    vi.mocked(commands.getFunctionKeyMode).mockResolvedValueOnce('media')

    expect(await getFunctionKeyMode()).toBe('media')
  })

  it('reads an unreachable backend as unknown, which keeps the prompt quiet', async () => {
    vi.mocked(commands.getFunctionKeyMode).mockRejectedValueOnce(new Error('IPC down'))

    expect(await getFunctionKeyMode()).toBe('unknown')
  })
})

describe('setStandardFunctionKeys', () => {
  it('hands the setting to the backend', async () => {
    vi.mocked(commands.setStandardFunctionKeys).mockResolvedValueOnce(undefined)

    await setStandardFunctionKeys(true)

    expect(commands.setStandardFunctionKeys).toHaveBeenCalledWith(true)
  })

  it('swallows a throw so the settings applier carries on', async () => {
    vi.mocked(commands.setStandardFunctionKeys).mockRejectedValueOnce(new Error('IPC down'))

    await expect(setStandardFunctionKeys(false)).resolves.toBeUndefined()
  })
})
