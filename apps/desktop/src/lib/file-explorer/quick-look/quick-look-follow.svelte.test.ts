/**
 * Quick Look cursor-follow: while the panel is open, the path under the cursor goes to the
 * backend after the cursor rests. A file inside an archive or on a phone is previewed too
 * (the backend copies it out): an archive entry keeps the quick pace, a phone's or server's
 * file waits longer, cursoring through either asks for the last entry only, and a file over
 * the size limit raises the one too-big toast.
 */

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { flushSync } from 'svelte'

const { quickLookSetPath, quickLookOpen, showQuickLookTooLarge } = vi.hoisted(() => ({
  quickLookSetPath: vi.fn(),
  quickLookOpen: vi.fn(),
  showQuickLookTooLarge: vi.fn(),
}))
vi.mock('#lib/tauri-commands/index.js', () => ({ quickLookSetPath, quickLookOpen, quickLookClose: vi.fn() }))
vi.mock('#lib/file-explorer/quick-look/quick-look-too-large.js', () => ({ showQuickLookTooLarge }))
vi.mock('#lib/logging/logger.js', () => ({
  getAppLogger: () => ({ debug: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn() }),
}))
// The pace reads the volume's kind: an empty list classifies by the id alone.
vi.mock('#lib/stores/volume-store.svelte.js', () => ({ getVolumes: () => [] }))
vi.mock('#lib/settings/reactive-settings.svelte.js', () => ({ getShowVirtualGitPortal: () => true }))

import { quickLookState, beginQuickLookOpen } from '#lib/file-explorer/quick-look/quick-look-state.svelte.js'
import { initQuickLookFollow } from './quick-look-follow.svelte'
import type { FilePaneAPI } from '../pane/types'

const cursor = $state({ path: '/x/a.txt' })
let dispose: (() => void) | null = null

function start(volumeId = 'root'): void {
  const pane = {
    getPathUnderCursor: () => cursor.path,
    getErrorState: () => null,
  } as unknown as FilePaneAPI
  dispose = $effect.root(() => {
    initQuickLookFollow({ getFocusedPane: () => 'left', getPaneRef: () => pane, getPaneVolumeId: () => volumeId })
  })
  flushSync()
}

/** Moves the cursor to `path` and lets the effect see it. */
function moveTo(path: string): void {
  cursor.path = path
  flushSync()
}

async function drain(): Promise<void> {
  for (let i = 0; i < 5; i++) await Promise.resolve()
}

beforeEach(() => {
  vi.useFakeTimers()
  vi.clearAllMocks()
  quickLookSetPath.mockResolvedValue({ kind: 'shown' })
  cursor.path = '/x/a.txt'
  quickLookState.isOpen = true
})

afterEach(() => {
  dispose?.()
  dispose = null
  quickLookState.isOpen = false
  vi.useRealTimers()
})

describe('Quick Look follow', () => {
  it('re-targets the panel to a file inside an archive at the quick pace', () => {
    start()
    vi.advanceTimersByTime(150)
    vi.clearAllMocks()

    moveTo('/x/photos.zip/a.jpg')
    vi.advanceTimersByTime(50)
    expect(quickLookSetPath).not.toHaveBeenCalled()
    vi.advanceTimersByTime(60)
    expect(quickLookSetPath).toHaveBeenCalledWith('/x/photos.zip/a.jpg', 'root')
  })

  it('asks for nothing on the way while a held arrow steps through an archive', () => {
    start()
    vi.advanceTimersByTime(150)
    vi.clearAllMocks()

    // Key repeat (~30 ms at the fastest macOS setting, ~83 ms at the default) beats the
    // 100 ms debounce, so only the entry the cursor rests on is pulled.
    for (const name of ['a.jpg', 'b.jpg', 'c.jpg', 'd.jpg']) {
      moveTo(`/x/photos.zip/${name}`)
      vi.advanceTimersByTime(83)
    }
    vi.advanceTimersByTime(100)

    expect(quickLookSetPath).toHaveBeenCalledTimes(1)
    expect(quickLookSetPath).toHaveBeenCalledWith('/x/photos.zip/d.jpg', 'root')
  })

  it('keeps the quick pace for an ordinary file, the archive file itself included', () => {
    start()
    vi.advanceTimersByTime(150)
    vi.clearAllMocks()

    moveTo('/x/photos.zip')
    vi.advanceTimersByTime(150)
    expect(quickLookSetPath).toHaveBeenCalledWith('/x/photos.zip', 'root')
  })

  it('waits longer on a phone, since a superseded pull there stops only between windows of up to 8 MiB', () => {
    start('mtp-1:1')
    vi.advanceTimersByTime(350)
    vi.clearAllMocks()

    moveTo('/DCIM/IMG_0002.jpg')
    vi.advanceTimersByTime(150)
    expect(quickLookSetPath).not.toHaveBeenCalled()
    vi.advanceTimersByTime(200)
    expect(quickLookSetPath).toHaveBeenCalledWith('/DCIM/IMG_0002.jpg', 'mtp-1:1')
  })

  it("waits longer on a phone's row in search results, judged by the row's own path", () => {
    start('search-results')
    vi.advanceTimersByTime(350)
    vi.clearAllMocks()

    moveTo('adb://test-device-1/sdcard/DCIM/IMG_0002.jpg')
    vi.advanceTimersByTime(150)
    expect(quickLookSetPath).not.toHaveBeenCalled()
    vi.advanceTimersByTime(200)
    expect(quickLookSetPath).toHaveBeenCalledWith('adb://test-device-1/sdcard/DCIM/IMG_0002.jpg', 'search-results')
  })

  it('says an entry is too big for Quick Look when the backend refuses it', async () => {
    quickLookSetPath.mockResolvedValue({ kind: 'tooLarge', size: 120_000_000, limit: 50_000_000 })
    start()
    moveTo('/x/videos.zip/huge.mov')
    vi.advanceTimersByTime(350)
    await drain()

    expect(showQuickLookTooLarge).toHaveBeenCalledWith(120_000_000, 50_000_000, '/x/videos.zip/huge.mov')
  })

  it('raises no toast once the panel closed while the copy was on its way', async () => {
    let answer!: (outcome: unknown) => void
    quickLookSetPath.mockReturnValue(new Promise((resolve) => (answer = resolve)))
    start()
    moveTo('/x/videos.zip/huge.mov')
    vi.advanceTimersByTime(350)

    quickLookState.isOpen = false
    flushSync()
    answer({ kind: 'tooLarge', size: 2, limit: 1 })
    await drain()

    expect(showQuickLookTooLarge).not.toHaveBeenCalled()
  })
})

describe('Quick Look follow while the first open is still copying', () => {
  /** ⇧Space on `path`: the panel isn't up yet, the copy-out is on its way. */
  function pressQuickLookOn(path: string): void {
    quickLookState.isOpen = false
    flushSync()
    cursor.path = path
    beginQuickLookOpen(path)
    flushSync()
  }

  it("doesn't ask again for the row the open is already pulling", async () => {
    start()
    pressQuickLookOn('/x/photos.zip/a.jpg')
    vi.advanceTimersByTime(350)
    await drain()

    expect(quickLookSetPath).not.toHaveBeenCalled()
    expect(quickLookOpen).not.toHaveBeenCalled()
  })

  it('opens the panel on the row the cursor rests on, not the one ⇧Space was pressed on', async () => {
    quickLookOpen.mockResolvedValue({ kind: 'shown' })
    start()
    pressQuickLookOn('/x/photos.zip/a.jpg')

    moveTo('/x/photos.zip/b.jpg')
    vi.advanceTimersByTime(50)
    moveTo('/x/photos.zip/c.jpg')
    vi.advanceTimersByTime(350)
    await drain()

    // An open, since a re-target of a panel that isn't up yet shows nothing.
    expect(quickLookSetPath).not.toHaveBeenCalled()
    expect(quickLookOpen).toHaveBeenCalledExactlyOnceWith('/x/photos.zip/c.jpg', 'root')
    expect(quickLookState.isOpen).toBe(true)

    // Once it showed, the next move re-targets the panel as usual.
    moveTo('/x/photos.zip/d.jpg')
    vi.advanceTimersByTime(350)
    expect(quickLookSetPath).toHaveBeenCalledWith('/x/photos.zip/d.jpg', 'root')
  })

  it('opens nothing when the row it lands on is too big, like a first open on it', async () => {
    quickLookOpen.mockResolvedValue({ kind: 'tooLarge', size: 2, limit: 1 })
    start()
    pressQuickLookOn('/x/photos.zip/a.jpg')

    moveTo('/x/videos.zip/huge.mov')
    vi.advanceTimersByTime(350)
    await drain()

    expect(showQuickLookTooLarge).toHaveBeenCalledWith(2, 1, '/x/videos.zip/huge.mov')
    expect(quickLookState.isOpen).toBe(false)
  })
})
