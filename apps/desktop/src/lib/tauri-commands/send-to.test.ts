/**
 * Tests for the "Send to" wrappers: a refused removal survives the throw as its typed reason,
 * the list answers empty when the backend can't, and a change hands over the whole new list.
 */

import { describe, it, expect, vi, beforeEach } from 'vitest'

const listeners = vi.hoisted(() => ({
  changed: undefined as undefined | ((event: { payload: unknown }) => void),
}))

vi.mock('#lib/ipc/bindings.js', () => ({
  commands: {
    sendToList: vi.fn(),
    sendToRemove: vi.fn(),
  },
  events: {
    sendToChanged: {
      listen: vi.fn((cb: (event: { payload: unknown }) => void) => {
        listeners.changed = cb
        return Promise.resolve(() => {})
      }),
    },
  },
}))

import { commands } from '#lib/ipc/bindings.js'
import type { SendToView } from '#lib/ipc/bindings.js'
import { onSendToChanged, SendToRefused, sendToList, sendToRemove } from './send-to'

const view: SendToView = {
  app: { bundleId: 'com.example.editor', path: '/Applications/Test Editor.app', displayName: 'Test Editor' },
  resolvedPath: '/Applications/Test Editor.app',
  icon: null,
}

beforeEach(() => {
  vi.clearAllMocks()
})

describe('send-to wrappers', () => {
  it('lists the apps the backend answers', async () => {
    vi.mocked(commands.sendToList).mockResolvedValueOnce([view])
    expect(await sendToList()).toEqual([view])
  })

  it('lists no apps when the backend refuses to answer', async () => {
    vi.mocked(commands.sendToList).mockRejectedValueOnce(new Error('not offered here'))
    expect(await sendToList()).toEqual([])
  })

  it('answers the list after a removal', async () => {
    vi.mocked(commands.sendToRemove).mockResolvedValueOnce({ status: 'ok', data: [] })
    expect(await sendToRemove(0)).toEqual([])
    expect(commands.sendToRemove).toHaveBeenCalledWith(0)
  })

  it('throws a refused removal with its typed reason', async () => {
    vi.mocked(commands.sendToRemove).mockResolvedValueOnce({ status: 'error', error: { kind: 'indexOutOfRange' } })
    const caught: unknown = await sendToRemove(7).catch((error: unknown) => error)
    expect(caught).toBeInstanceOf(SendToRefused)
    expect((caught as SendToRefused).failure).toEqual({ kind: 'indexOutOfRange' })
  })

  it('hands over the whole new list on a change', async () => {
    const handler = vi.fn()
    await onSendToChanged(handler)
    listeners.changed?.({ payload: { apps: [view] } })
    expect(handler).toHaveBeenCalledWith([view])
  })
})
