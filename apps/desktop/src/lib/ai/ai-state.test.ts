import { describe, it, expect, vi, beforeEach } from 'vitest'
import { listen } from '@tauri-apps/api/event'

vi.mock('#lib/tauri-commands/index.js', async () => {
  const { listen: listenMock } = await import('@tauri-apps/api/event')
  // The typed `onAi*` wrappers route through `@tauri-apps/api/event`'s `listen`
  // under each event's wire name; mirror that here so the test's `listen`
  // mock (keyed on the wire name) still captures the callback.
  const wrap =
    (eventName: string) =>
    (handler: (payload: unknown) => void): Promise<() => void> =>
      Promise.resolve(
        listenMock(eventName, (event?: { payload: unknown }) => {
          handler(event?.payload)
        }) as unknown as () => void,
      )
  return {
    getAiStatus: vi.fn(),
    getAiModelInfo: vi.fn(),
    startAiDownload: vi.fn(),
    cancelAiDownload: vi.fn(),
    isE2eMode: vi.fn().mockResolvedValue(false),
    onAiDownloadProgress: wrap('ai-download-progress'),
    onAiStarting: wrap('ai-starting'),
    onAiServerReady: wrap('ai-server-ready'),
    onAiServerDown: wrap('ai-server-down'),
    onAiInstalling: wrap('ai-installing'),
    onAiInstallComplete: wrap('ai-install-complete'),
  }
})

vi.mock('#lib/settings/index.js', () => ({
  getSetting: vi.fn((key: string) => {
    if (key === 'ai.provider') return 'local'
    return undefined
  }),
}))

import { getAiStatus, getAiModelInfo, cancelAiDownload } from '#lib/tauri-commands/index.js'
import { getAiState, initAiState, handleCancel, handleGotIt, resetForTesting } from './ai-state.svelte'

const mockModelInfo = {
  id: 'ministral-3b-instruct-q4km',
  displayName: 'Ministral 3B',
  sizeBytes: 2147023008,
  kvBytesPerToken: 106496,
  baseOverheadBytes: 3500000000,
}

describe('ai-state', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    resetForTesting()
  })

  describe('getAiState', () => {
    it('returns initial hidden state', () => {
      const state = getAiState()
      expect(state.notificationState).toBe('hidden')
      expect(state.downloadProgress).toBeNull()
      expect(state.progressText).toBe('')
    })
  })

  describe('initAiState', () => {
    it('stays hidden when status is offer (wizard owns AI consent now)', async () => {
      vi.mocked(getAiStatus).mockResolvedValue('offer')
      vi.mocked(getAiModelInfo).mockResolvedValue(mockModelInfo)

      await initAiState()

      const state = getAiState()
      expect(state.notificationState).toBe('hidden')
    })

    it('stays hidden when status is available', async () => {
      vi.mocked(getAiStatus).mockResolvedValue('available')
      vi.mocked(getAiModelInfo).mockResolvedValue(mockModelInfo)

      await initAiState()

      const state = getAiState()
      expect(state.notificationState).toBe('hidden')
    })

    it('stays hidden when status is unavailable', async () => {
      vi.mocked(getAiStatus).mockResolvedValue('unavailable')
      vi.mocked(getAiModelInfo).mockResolvedValue(mockModelInfo)

      await initAiState()

      const state = getAiState()
      expect(state.notificationState).toBe('hidden')
    })

    it('registers event listeners and returns cleanup function', async () => {
      vi.mocked(getAiStatus).mockResolvedValue('offer')
      vi.mocked(getAiModelInfo).mockResolvedValue(mockModelInfo)
      const unlistenFns = [vi.fn(), vi.fn(), vi.fn(), vi.fn(), vi.fn(), vi.fn()]
      for (const unlisten of unlistenFns) vi.mocked(listen).mockResolvedValueOnce(unlisten)

      const cleanup = await initAiState()

      expect(listen).toHaveBeenCalledTimes(6)
      expect(listen).toHaveBeenCalledWith('ai-server-down', expect.any(Function))
      expect(listen).toHaveBeenCalledWith('ai-download-progress', expect.any(Function))
      expect(listen).toHaveBeenCalledWith('ai-installing', expect.any(Function))
      expect(listen).toHaveBeenCalledWith('ai-install-complete', expect.any(Function))
      expect(listen).toHaveBeenCalledWith('ai-starting', expect.any(Function))
      expect(listen).toHaveBeenCalledWith('ai-server-ready', expect.any(Function))

      cleanup()
      for (const unlisten of unlistenFns) {
        expect(unlisten).toHaveBeenCalledOnce()
      }
    })
  })

  describe('server lifecycle events', () => {
    function captureListeners(): Map<string, () => void> {
      const callbacks = new Map<string, () => void>()
      vi.mocked(listen).mockImplementation((event, callback) => {
        callbacks.set(event, () => {
          ;(callback as (event: { payload: unknown }) => void)({ payload: null })
        })
        return Promise.resolve(() => {})
      })
      return callbacks
    }

    it('shows the starting notice while the model loads and hides it when the load ends without success', async () => {
      vi.mocked(getAiStatus).mockResolvedValue('available')
      vi.mocked(getAiModelInfo).mockResolvedValue(mockModelInfo)
      const callbacks = captureListeners()
      await initAiState()

      callbacks.get('ai-starting')?.()
      expect(getAiState().notificationState).toBe('starting')
      callbacks.get('ai-server-down')?.()
      expect(getAiState().notificationState).toBe('hidden')
    })

    it('leaves an install notice alone when the server goes down', async () => {
      vi.mocked(getAiStatus).mockResolvedValue('available')
      vi.mocked(getAiModelInfo).mockResolvedValue(mockModelInfo)
      const callbacks = captureListeners()
      await initAiState()

      callbacks.get('ai-install-complete')?.()
      callbacks.get('ai-server-down')?.()
      expect(getAiState().notificationState).toBe('ready')
    })
  })

  describe('handleCancel', () => {
    it('calls cancelAiDownload and hides notification', async () => {
      vi.mocked(getAiStatus).mockResolvedValue('available')
      vi.mocked(getAiModelInfo).mockResolvedValue(mockModelInfo)
      vi.mocked(cancelAiDownload).mockResolvedValue(undefined)

      await initAiState()

      await handleCancel()

      expect(cancelAiDownload).toHaveBeenCalledOnce()
      const state = getAiState()
      expect(state.notificationState).toBe('hidden')
      expect(state.downloadProgress).toBeNull()
    })
  })

  describe('handleGotIt', () => {
    it('hides the notification', async () => {
      vi.mocked(getAiStatus).mockResolvedValue('available')
      vi.mocked(getAiModelInfo).mockResolvedValue(mockModelInfo)
      await initAiState()

      handleGotIt()

      expect(getAiState().notificationState).toBe('hidden')
    })
  })

  describe('download progress events', () => {
    it('updates progress state on ai-download-progress event', async () => {
      vi.mocked(getAiStatus).mockResolvedValue('available')
      vi.mocked(getAiModelInfo).mockResolvedValue(mockModelInfo)
      let progressCallback: ((event: { payload: unknown }) => void) | undefined
      vi.mocked(listen).mockImplementation((event, callback) => {
        if (event === 'ai-download-progress') {
          progressCallback = callback as (event: { payload: unknown }) => void
        }
        return Promise.resolve(() => {})
      })

      await initAiState()

      progressCallback?.({
        payload: { bytesDownloaded: 1000000, totalBytes: 4000000, speed: 50000, etaSeconds: 60 },
      })

      const state = getAiState()
      expect(state.downloadProgress).not.toBeNull()
      expect(state.downloadProgress?.bytesDownloaded).toBe(1000000)
      expect(state.progressText).toContain('25%')
    })

    it('shows "Starting download…" when totalBytes is 0', async () => {
      vi.mocked(getAiStatus).mockResolvedValue('available')
      vi.mocked(getAiModelInfo).mockResolvedValue(mockModelInfo)
      let progressCallback: ((event: { payload: unknown }) => void) | undefined
      vi.mocked(listen).mockImplementation((event, callback) => {
        if (event === 'ai-download-progress') {
          progressCallback = callback as (event: { payload: unknown }) => void
        }
        return Promise.resolve(() => {})
      })

      await initAiState()

      progressCallback?.({ payload: { bytesDownloaded: 0, totalBytes: 0, speed: 0, etaSeconds: 0 } })

      const state = getAiState()
      expect(state.progressText).toBe('Starting download…')
    })

    it('sets installing state on ai-installing event', async () => {
      vi.mocked(getAiStatus).mockResolvedValue('available')
      vi.mocked(getAiModelInfo).mockResolvedValue(mockModelInfo)
      let installingCallback: (() => void) | undefined
      vi.mocked(listen).mockImplementation((event, callback) => {
        if (event === 'ai-installing') {
          installingCallback = callback as () => void
        }
        return Promise.resolve(() => {})
      })

      await initAiState()

      installingCallback?.()

      const state = getAiState()
      expect(state.notificationState).toBe('installing')
      expect(state.downloadProgress).toBeNull()
    })

    it('sets ready state on ai-install-complete event', async () => {
      vi.mocked(getAiStatus).mockResolvedValue('available')
      vi.mocked(getAiModelInfo).mockResolvedValue(mockModelInfo)
      let completeCallback: (() => void) | undefined
      vi.mocked(listen).mockImplementation((event, callback) => {
        if (event === 'ai-install-complete') {
          completeCallback = callback as () => void
        }
        return Promise.resolve(() => {})
      })

      await initAiState()

      completeCallback?.()

      const state = getAiState()
      expect(state.notificationState).toBe('ready')
      expect(state.downloadProgress).toBeNull()
    })
  })
})
