/**
 * The temp drag image's lifecycle (ERR-R53YX): each drag owns its own PNG, so one
 * session's deferred cleanup can never delete the file a later drag just wrote, and a
 * drag start that rejects ends the drag quietly (a WARN log) instead of escaping as an
 * unhandled rejection that auto-sends an error report.
 */
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest'

const h = vi.hoisted(() => ({
  files: new Set<string>(),
  startedWith: [] as string[],
  /** Whether each `startDragPaths` call found its icon on disk, as the backend checks. */
  iconExistedAtStart: [] as boolean[],
  /** Holds `clearSelfDragOverlay` open so an ended session's cleanup runs late. */
  overlayClearGate: null as Promise<void> | null,
  prepareOverlayError: null as Error | null,
  warn: vi.fn(),
}))

vi.mock('@tauri-apps/api/path', () => ({
  tempDir: () => Promise.resolve('/tmp'),
  join: (...parts: string[]) => Promise.resolve(parts.join('/')),
}))
vi.mock('@tauri-apps/plugin-fs', () => ({
  writeFile: (path: string) => {
    h.files.add(path)
    return Promise.resolve()
  },
  remove: (path: string) => {
    h.files.delete(path)
    return Promise.resolve()
  },
}))
vi.mock('#lib/icon-cache.js', () => ({ getCachedIcon: () => 'data:image/png;base64,AA==' }))
vi.mock('#lib/tauri-commands/index.js', () => ({
  startDragPaths: (_paths: string[], iconPath: string) => {
    h.startedWith.push(iconPath)
    h.iconExistedAtStart.push(h.files.has(iconPath))
    return Promise.resolve()
  },
  prepareSelfDragOverlay: () => (h.prepareOverlayError ? Promise.reject(h.prepareOverlayError) : Promise.resolve()),
  clearSelfDragOverlay: () => h.overlayClearGate ?? Promise.resolve(),
  setSelfDragResolvedOperation: () => Promise.resolve(),
}))
vi.mock('#lib/logging/logger.js', () => ({
  getAppLogger: () => ({ warn: h.warn, info: vi.fn(), debug: vi.fn(), error: vi.fn() }),
}))
vi.mock('#lib/settings/settings-store.js', () => ({ getSetting: vi.fn(() => 5) }))
vi.mock('../rename/rename-activation', () => ({ cancelClickToRename: vi.fn() }))
vi.mock('./drag-image-renderer', () => ({ renderDragImage: () => Promise.reject(new Error('no canvas here')) }))

import { startSelectionDragTracking, cancelDragTracking, endSelfDragSession, getIsDraggingFromSelf } from './drag-drop'

/** Long enough for a started drag's async chain to reach `startDragPaths`. */
function settle(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 50))
}

/** Presses a local file and moves past the threshold, starting a single-file drag. */
function dragFile(path: string): void {
  startSelectionDragTracking(new MouseEvent('mousedown', { clientX: 0, clientY: 0 }), {
    type: 'single',
    path,
    iconId: 'ext:txt',
    index: 1,
    sourceVolumeId: 'root',
    sourcePath: '/Users/test_user_1',
  })
  document.dispatchEvent(new MouseEvent('mousemove', { clientX: 40, clientY: 0 }))
}

const unhandled: unknown[] = []
const onUnhandled = (reason: unknown) => unhandled.push(reason)

describe('the temp drag image', () => {
  beforeEach(async () => {
    cancelDragTracking()
    h.overlayClearGate = null
    h.prepareOverlayError = null
    await endSelfDragSession()
    h.files.clear()
    h.startedWith.length = 0
    h.iconExistedAtStart.length = 0
    h.warn.mockClear()
    unhandled.length = 0
    process.on('unhandledRejection', onUnhandled)
  })

  afterEach(() => {
    process.off('unhandledRejection', onUnhandled)
  })

  it("survives the previous session's late cleanup when the next drag starts right after a drop", async () => {
    dragFile('/Users/test_user_1/first.txt')
    await settle()

    // The drop ends the first session, but its cleanup waits on the overlay clear...
    let releaseClear = () => {}
    h.overlayClearGate = new Promise((resolve) => (releaseClear = resolve))
    const ending = endSelfDragSession()

    // ...while the next drag writes its image and starts.
    dragFile('/Users/test_user_1/second.txt')
    await settle()
    releaseClear()
    await ending

    expect(h.iconExistedAtStart).toEqual([true, true])
    const [firstIcon, secondIcon] = h.startedWith
    expect(secondIcon).not.toBe(firstIcon)
    // The first session removed only its own file; the live drag's image stays on disk.
    expect(h.files.has(firstIcon)).toBe(false)
    expect(h.files.has(secondIcon)).toBe(true)
  })

  it("removes a session's image that never got a drop once the next drag starts", async () => {
    // A drag that ends outside our window never reaches the drop handler.
    dragFile('/Users/test_user_1/first.txt')
    await settle()
    dragFile('/Users/test_user_1/second.txt')
    await settle()

    const [firstIcon, secondIcon] = h.startedWith
    expect([...h.files]).toEqual([secondIcon])
    expect(firstIcon).not.toBe(secondIcon)
  })

  it('ends a drag whose start rejects with a WARN log, never an unhandled rejection', async () => {
    h.prepareOverlayError = new Error('overlay refused')
    dragFile('/Users/test_user_1/first.txt')
    await settle()

    expect(unhandled).toEqual([])
    expect(h.warn).toHaveBeenCalledOnce()
    expect(h.startedWith).toEqual([])
    expect(getIsDraggingFromSelf()).toBe(false)
    expect(h.files.size).toBe(0)
  })
})
