/**
 * Get info: a Finder the user locked Cmdr out of gets the toast with the way back,
 * any other refusal gets a plain one, and a normal press says nothing.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest'
import type { GetInfoError } from '#lib/tauri-commands/index.js'

const m = vi.hoisted(() => ({
  getInfo: vi.fn<(path: string) => Promise<void>>(),
  addToast: vi.fn(),
}))

vi.mock('#lib/ui/toast/index.js', () => ({ addToast: m.addToast }))
vi.mock('#lib/tauri-commands/index.js', async () => {
  const actual = await vi.importActual<typeof import('#lib/tauri-commands/file-actions.js')>(
    '#lib/tauri-commands/file-actions.js',
  )
  return { getInfo: m.getInfo, asGetInfoError: actual.asGetInfoError, GetInfoFailure: actual.GetInfoFailure }
})
vi.mock('#lib/stores/volume-store.svelte.js', () => ({ getVolumes: () => [] }))
vi.mock('./FinderAutomationOffToastContent.svelte', () => ({ default: 'FinderAutomationOffToastContent' }))

import { GetInfoFailure } from '#lib/tauri-commands/file-actions.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { openGetInfoOrExplain } from './get-info-open'

const { getInfo, addToast } = m

function refuseWith(failure: GetInfoError): void {
  getInfo.mockRejectedValue(new GetInfoFailure(failure))
}

beforeEach(() => {
  vi.clearAllMocks()
  getInfo.mockResolvedValue(undefined)
})

describe('openGetInfoOrExplain', () => {
  it('asks for the window and says nothing when Finder takes the ask', async () => {
    await openGetInfoOrExplain('root', '/Users/test_user_10/notes.txt')

    expect(getInfo).toHaveBeenCalledExactlyOnceWith('/Users/test_user_10/notes.txt')
    expect(addToast).not.toHaveBeenCalled()
  })

  it('shows the Automation toast when the user turned off control of Finder', async () => {
    refuseWith({ type: 'automationDenied' })

    await openGetInfoOrExplain('root', '/Users/test_user_10/notes.txt')

    expect(addToast).toHaveBeenCalledExactlyOnceWith(
      'FinderAutomationOffToastContent',
      expect.objectContaining({ id: 'get-info', dismissal: 'persistent' }),
    )
  })

  it.each([
    ['a server', 'webdav-test', 'webdav://testnas.local/docs/notes.txt'],
    ['a phone', 'mtp-1', '/DCIM/photo.jpg'],
    ['an archive', 'root', '/Users/test_user_10/trip.zip/photo.jpg'],
  ])('says Finder can’t see an item on %s, and never asks Finder', async (_place, volumeId, path) => {
    await openGetInfoOrExplain(volumeId, path)

    expect(getInfo).not.toHaveBeenCalled()
    expect(addToast).toHaveBeenCalledExactlyOnceWith(
      tString('commands.handler.getInfo.notOnThisMac'),
      expect.objectContaining({ id: 'get-info', level: 'info' }),
    )
  })

  it('says the same when only the backend can tell', async () => {
    refuseWith({ type: 'notOnThisMac' })

    await openGetInfoOrExplain('root', '/Users/test_user_10/notes.txt')

    expect(addToast).toHaveBeenCalledExactlyOnceWith(
      tString('commands.handler.getInfo.notOnThisMac'),
      expect.objectContaining({ level: 'info' }),
    )
  })

  it.each<GetInfoError>([{ type: 'launchRefused', errno: 2 }, { type: 'timedOut' }])(
    'says it couldn’t reach Finder for $type',
    async (failure) => {
      refuseWith(failure)

      await openGetInfoOrExplain('root', '/Users/test_user_10/notes.txt')

      expect(addToast).toHaveBeenCalledExactlyOnceWith(
        expect.any(String),
        expect.objectContaining({ id: 'get-info', level: 'error' }),
      )
    },
  )
})
