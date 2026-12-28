import { describe, it, expect, vi, beforeEach } from 'vitest'
import type { NavigateIntent, NavigateResult } from './navigate/navigate'
import type { FilePaneAPI } from './types'
import type { NetworkHost } from '../types'

const net = vi.hoisted(() => ({ hosts: [] as NetworkHost[] }))
vi.mock('../network/network-store.svelte', () => ({ getNetworkHosts: () => net.hosts, setListedAccount: vi.fn() }))

const { resolveLocationSpy } = vi.hoisted(() => ({
  resolveLocationSpy: vi.fn<(path: string) => Promise<{ volumeId: string; path: string } | null>>(),
}))
vi.mock('../navigation/navigate-and-select', () => ({ resolveLocationOrToast: resolveLocationSpy }))

import { createPaneMirror, type PaneMirrorDeps } from './pane-mirror'

const testnas: NetworkHost = {
  id: 'testnas-id',
  name: 'Testnas',
  hostname: 'testnas.local',
  port: 445,
  source: 'discovered',
}

function makePaneRef(overrides: Record<string, unknown> = {}) {
  return {
    getCursorEntry: vi.fn(() => null),
    refreshCursorEntry: vi.fn(() => Promise.resolve(null)),
    whenLoadSettles: vi.fn(() => Promise.resolve()),
    getCurrentPath: vi.fn(() => '/x'),
    openShareList: vi.fn(),
    ...overrides,
  }
}

function setup(opts: {
  refs?: Record<'left' | 'right', ReturnType<typeof makePaneRef> | undefined>
  volumeIdByPane?: Record<'left' | 'right', string>
  pathByPane?: Record<'left' | 'right', string>
  focused?: 'left' | 'right'
}) {
  const shown = {
    left: { volumeId: opts.volumeIdByPane?.left ?? 'root', path: opts.pathByPane?.left ?? '/' },
    right: { volumeId: opts.volumeIdByPane?.right ?? 'root', path: opts.pathByPane?.right ?? '/' },
  }
  const navigate = vi.fn<(i: NavigateIntent) => NavigateResult>((intent) => {
    if ('goTo' in intent.to) shown[intent.pane] = { ...intent.to.goTo }
    return { status: 'started', settled: Promise.resolve() }
  })
  const setFocusedPane = vi.fn()
  let focused = opts.focused ?? 'left'
  const moveCursorByName = vi.fn<PaneMirrorDeps['moveCursorByName']>(() => Promise.resolve(true))
  const deps: PaneMirrorDeps = {
    navigate,
    moveCursorByName,
    getPaneRef: (p) => opts.refs?.[p] as unknown as FilePaneAPI | undefined,
    getPaneVolumeId: (p) => shown[p].volumeId,
    getPanePath: (p) => shown[p].path,
    getFocusedPane: () => focused,
    setFocusedPane: (p) => {
      focused = p
      setFocusedPane(p)
    },
  }
  return {
    mirror: createPaneMirror(deps),
    navigate,
    moveCursorByName,
    setFocusedPane,
    /** What the user does while a resolve is out: move focus to the other pane. */
    focus: (pane: 'left' | 'right') => {
      focused = pane
    },
    focused: () => focused,
    /** What the user does while a read is out: take `pane` somewhere else. */
    takeTo: (pane: 'left' | 'right', path: string) => {
      shown[pane] = { ...shown[pane], path }
    },
  }
}

describe('createPaneMirror', () => {
  beforeEach(() => vi.clearAllMocks())

  it('is a no-op when source and target are the same pane', () => {
    const { mirror, navigate } = setup({ refs: { left: makePaneRef(), right: makePaneRef() } })
    mirror.copyPathBetweenPanes({ source: 'left', target: 'left' })
    expect(navigate).not.toHaveBeenCalled()
  })

  it('mirrors a local listing to the target pane via a goTo/mirror navigation', () => {
    const left = makePaneRef()
    const right = makePaneRef()
    const { mirror, navigate } = setup({
      refs: { left, right },
      volumeIdByPane: { left: 'root', right: 'usb' },
      pathByPane: { left: '/a/b', right: '/x' },
      focused: 'right', // source (left) not focused → no cursor refine
    })

    mirror.copyPathBetweenPanes({ source: 'left', target: 'right' })

    expect(navigate).toHaveBeenCalledWith({
      pane: 'right',
      to: { goTo: { volumeId: 'root', path: '/a/b' } },
      source: 'mirror',
    })
  })

  it('refines to the folder under the cursor when the source pane is focused', async () => {
    // The row is RE-READ: a right-click or arrow just before must not act on the row left behind.
    const left = makePaneRef({
      getCursorEntry: vi.fn(() => ({ isDirectory: true, name: 'stale', path: '/a/b/stale' }) as never),
      refreshCursorEntry: vi.fn(() => Promise.resolve({ isDirectory: true, name: 'sub', path: '/a/b/sub' } as never)),
    })
    const right = makePaneRef()
    const { mirror, navigate } = setup({
      refs: { left, right },
      volumeIdByPane: { left: 'root', right: 'usb' },
      pathByPane: { left: '/a/b', right: '/x' },
      focused: 'left',
    })

    mirror.copyPathBetweenPanes({ source: 'left', target: 'right' })

    await vi.waitFor(() => {
      expect(navigate).toHaveBeenCalledWith({
        pane: 'right',
        to: { goTo: { volumeId: 'root', path: '/a/b/sub' } },
        source: 'mirror',
      })
    })
  })

  it('copies the pane location exactly, cursor or not, with followCursor: false (Clone pane)', () => {
    const getCursorEntry = vi.fn(() => ({ isDirectory: true, name: 'sub', path: '/a/b/sub' }) as never)
    const left = makePaneRef({ getCursorEntry })
    const right = makePaneRef()
    const { mirror, navigate } = setup({
      refs: { left, right },
      volumeIdByPane: { left: 'root', right: 'usb' },
      pathByPane: { left: '/a/b', right: '/x' },
      focused: 'left',
    })

    mirror.copyPathBetweenPanes({ source: 'left', target: 'right', followCursor: false })

    expect(navigate).toHaveBeenCalledWith({
      pane: 'right',
      to: { goTo: { volumeId: 'root', path: '/a/b' } },
      source: 'mirror',
    })
    expect(getCursorEntry).not.toHaveBeenCalled()
  })

  it('skips the redundant navigation when the target already shows the same volume + path', () => {
    const { mirror, navigate, setFocusedPane } = setup({
      refs: { left: makePaneRef(), right: makePaneRef() },
      volumeIdByPane: { left: 'root', right: 'root' },
      pathByPane: { left: '/same', right: '/same' },
      focused: 'right',
    })

    mirror.copyPathBetweenPanes({ source: 'left', target: 'right' })

    expect(navigate).not.toHaveBeenCalled()
    // Focus was already on 'right' (the original), so no restore write is needed.
    expect(setFocusedPane).not.toHaveBeenCalled()
  })

  it('opens the SMB server under the Servers list’s cursor as its share list (the row’s path) in the target pane', async () => {
    // The row is RE-READ: the displayed copy runs a debounce behind a move.
    const left = makePaneRef({
      refreshCursorEntry: vi.fn(() =>
        Promise.resolve({
          isDirectory: true,
          name: 'Testnas',
          path: 'smb://testnas',
          serverMeta: { protocol: 'smb' },
        } as never),
      ),
    })
    const right = makePaneRef()
    const { mirror, navigate } = setup({
      refs: { left, right },
      volumeIdByPane: { left: 'network', right: 'root' },
      pathByPane: { left: 'smb://', right: '/x' },
      focused: 'left',
    })

    mirror.copyPathBetweenPanes({ source: 'left', target: 'right' })

    await vi.waitFor(() => {
      expect(navigate).toHaveBeenCalledWith({
        pane: 'right',
        to: { goTo: { volumeId: 'network', path: 'smb://testnas' } },
        source: 'mirror',
      })
    })
  })

  it('sends the target to the Servers list (a volume select, never a remembered share list) from any other row', async () => {
    const { mirror, navigate } = setup({
      refs: { left: makePaneRef(), right: makePaneRef() },
      volumeIdByPane: { left: 'network', right: 'root' },
      pathByPane: { left: 'smb://', right: '/x' },
      focused: 'left',
    })

    mirror.copyPathBetweenPanes({ source: 'left', target: 'right' })

    await vi.waitFor(() => {
      expect(navigate).toHaveBeenCalledWith({
        pane: 'right',
        to: { selectVolume: { volumeId: 'network', path: 'smb://' } },
        source: 'mirror',
      })
    })
  })

  it('opens the same share list from a share list, mounting the share under the cursor once it lands', async () => {
    net.hosts = [testnas]
    // The displayed copy still names `..` a debounce behind the move; the fresh read names the share.
    const left = makePaneRef({
      getCursorEntry: vi.fn(() => ({ isDirectory: true, name: '..', path: 'smb://' }) as never),
      refreshCursorEntry: vi.fn(() =>
        Promise.resolve({ isDirectory: true, name: 'public', path: 'smb://testnas/public' } as never),
      ),
    })
    const right = makePaneRef()
    const { mirror, navigate } = setup({
      refs: { left, right },
      volumeIdByPane: { left: 'network', right: 'root' },
      pathByPane: { left: 'smb://testnas', right: '/x' },
      focused: 'left',
    })

    mirror.copyPathBetweenPanes({ source: 'left', target: 'right' })

    // ❌ Never the share's `smb://` path: a share is mounted, not navigated to.
    await vi.waitFor(() => {
      expect(right.openShareList).toHaveBeenCalledWith(testnas, { mount: 'public' })
    })
    expect(navigate).not.toHaveBeenCalled()
  })

  it('opens the share list alone with the cursor on `..`', async () => {
    net.hosts = [testnas]
    const left = makePaneRef({
      refreshCursorEntry: vi.fn(() => Promise.resolve({ isDirectory: true, name: '..', path: 'smb://' } as never)),
    })
    const right = makePaneRef()
    const { mirror } = setup({
      refs: { left, right },
      volumeIdByPane: { left: 'network', right: 'root' },
      pathByPane: { left: 'smb://testnas', right: '/x' },
      focused: 'left',
    })

    mirror.copyPathBetweenPanes({ source: 'left', target: 'right' })

    await vi.waitFor(() => {
      expect(right.openShareList).toHaveBeenCalledWith(testnas, { mount: undefined })
    })
  })

  /** A focused left pane on `volumeId` with the cursor on `row`. */
  function withCursorOn(row: Record<string, unknown>, volumeId = 'root', path = '/a/b') {
    const left = makePaneRef({ refreshCursorEntry: vi.fn(() => Promise.resolve(row as never)) })
    const right = makePaneRef()
    return {
      right,
      ...setup({
        refs: { left, right },
        volumeIdByPane: { left: volumeId, right: 'root' },
        pathByPane: { left: path, right: '/x' },
        focused: 'left',
      }),
    }
  }

  const snapshotRow = (path: string, isDirectory: boolean) =>
    withCursorOn({ name: `~${path}`, path, isDirectory }, 'search-results', 'search-results://s1')

  const goTo = (volumeId: string, path: string) => ({
    pane: 'right',
    to: { goTo: { volumeId, path } },
    source: 'mirror',
  })

  /** Lets every already-resolved promise run. */
  const flush = () => new Promise((resolve) => setTimeout(resolve))

  it('keeps the pane’s own folder from a `..` row or a file', async () => {
    for (const row of [
      { name: '..', path: '/a', isDirectory: true },
      { name: 'c.txt', path: '/a/b/c.txt', isDirectory: false },
    ]) {
      const { mirror, navigate, moveCursorByName } = withCursorOn(row)
      mirror.copyPathBetweenPanes({ source: 'left', target: 'right' })
      await flush()
      expect(navigate).toHaveBeenCalledExactlyOnceWith(goTo('root', '/a/b'))
      expect(moveCursorByName).not.toHaveBeenCalled()
    }
  })

  it('follows a redirect row, as Enter does', async () => {
    const { mirror, navigate } = withCursorOn({
      name: 'wt',
      path: '/a/b/wt',
      redirectToPath: '/a/elsewhere',
      isDirectory: true,
    })
    mirror.copyPathBetweenPanes({ source: 'left', target: 'right' })
    await flush()
    expect(navigate).toHaveBeenCalledExactlyOnceWith(goTo('root', '/a/elsewhere'))
  })

  it('opens a search result’s folder on the volume holding it, keeping focus', async () => {
    resolveLocationSpy.mockResolvedValue({ volumeId: 'usb', path: '/Volumes/USB/photos' })
    const { mirror, navigate, focused } = snapshotRow('/Volumes/USB/photos', true)
    mirror.copyPathBetweenPanes({ source: 'left', target: 'right' })
    await flush()
    expect(resolveLocationSpy).toHaveBeenCalledWith('/Volumes/USB/photos')
    expect(navigate).toHaveBeenCalledExactlyOnceWith(goTo('usb', '/Volumes/USB/photos'))
    expect(focused()).toBe('left')
  })

  it('opens the folder holding a search result’s file, with the cursor on the file', async () => {
    resolveLocationSpy.mockResolvedValue({ volumeId: 'usb', path: '/Volumes/USB/photos' })
    const { mirror, navigate, moveCursorByName, right, focused } = snapshotRow('/Volumes/USB/photos/cat.jpg', false)
    mirror.copyPathBetweenPanes({ source: 'left', target: 'right' })
    await flush()
    expect(resolveLocationSpy).toHaveBeenCalledWith('/Volumes/USB/photos')
    expect(navigate).toHaveBeenCalledExactlyOnceWith(goTo('usb', '/Volumes/USB/photos'))
    expect(right.whenLoadSettles).toHaveBeenCalled()
    expect(moveCursorByName).toHaveBeenCalledExactlyOnceWith(right, 'cat.jpg')
    expect(focused()).toBe('left')
  })

  it('moves only the cursor when the other pane already shows the file’s folder', async () => {
    resolveLocationSpy.mockResolvedValue({ volumeId: 'root', path: '/x' })
    const { mirror, navigate, moveCursorByName, right } = snapshotRow('/x/cat.jpg', false)
    mirror.copyPathBetweenPanes({ source: 'left', target: 'right' })
    await flush()
    expect(navigate).not.toHaveBeenCalled()
    expect(moveCursorByName).toHaveBeenCalledExactlyOnceWith(right, 'cat.jpg')
  })

  it('does nothing when the result’s drive can’t be reached', async () => {
    resolveLocationSpy.mockResolvedValue(null)
    for (const isDirectory of [true, false]) {
      const { mirror, navigate, moveCursorByName } = snapshotRow('/gone/thing', isDirectory)
      mirror.copyPathBetweenPanes({ source: 'left', target: 'right' })
      await flush()
      expect(navigate).not.toHaveBeenCalled()
      expect(moveCursorByName).not.toHaveBeenCalled()
    }
  })

  it('leaves focus where the user moved it while a resolve was out', async () => {
    let answer: (location: { volumeId: string; path: string }) => void = () => {}
    resolveLocationSpy.mockReturnValue(new Promise((resolve) => (answer = resolve)))
    const { mirror, navigate, focus, focused, setFocusedPane } = snapshotRow('/x/photos', true)
    mirror.copyPathBetweenPanes({ source: 'left', target: 'right' })
    await flush()
    focus('right')
    answer({ volumeId: 'root', path: '/x/photos' })
    await flush()
    expect(navigate).toHaveBeenCalledOnce()
    expect(focused()).toBe('right')
    expect(setFocusedPane).not.toHaveBeenCalled()
  })

  it('drops a resolve that a later mirror overtook', async () => {
    let answer: (location: { volumeId: string; path: string }) => void = () => {}
    resolveLocationSpy.mockReturnValue(new Promise((resolve) => (answer = resolve)))
    const { mirror, navigate } = snapshotRow('/slow/photos', true)
    mirror.copyPathBetweenPanes({ source: 'left', target: 'right' })
    await flush()
    // Clone pane, mid-resolve: the newer mirror wins.
    mirror.copyPathBetweenPanes({ source: 'right', target: 'left' })
    answer({ volumeId: 'root', path: '/slow/photos' })
    await flush()
    expect(navigate).toHaveBeenCalledExactlyOnceWith({
      pane: 'left',
      to: { goTo: { volumeId: 'root', path: '/x' } },
      source: 'mirror',
    })
  })

  it('leaves a pane the user took elsewhere while a resolve was out', async () => {
    let answer: (location: { volumeId: string; path: string }) => void = () => {}
    resolveLocationSpy.mockReturnValue(new Promise((resolve) => (answer = resolve)))
    const { mirror, navigate, takeTo } = snapshotRow('/slow/photos', true)
    mirror.copyPathBetweenPanes({ source: 'left', target: 'right' })
    await flush()
    takeTo('right', '/somewhere')
    answer({ volumeId: 'root', path: '/slow/photos' })
    await flush()
    expect(navigate).not.toHaveBeenCalled()
  })

  it('still mirrors when the target only finished a load it had already started', async () => {
    let answer: (location: { volumeId: string; path: string }) => void = () => {}
    resolveLocationSpy.mockReturnValue(new Promise((resolve) => (answer = resolve)))
    const { mirror, navigate, right, takeTo } = snapshotRow('/x/photos', true)
    // An earlier ⌘→ is still loading: the pane is headed there, but its tab says so only once it lands.
    right.getCurrentPath.mockReturnValue('/earlier')
    mirror.copyPathBetweenPanes({ source: 'left', target: 'right' })
    await flush()
    takeTo('right', '/earlier')
    answer({ volumeId: 'root', path: '/x/photos' })
    await flush()
    expect(navigate).toHaveBeenCalledExactlyOnceWith(goTo('root', '/x/photos'))
  })

  it('doesn’t move the cursor onto a namesake in a folder the user went to since', async () => {
    resolveLocationSpy.mockResolvedValue({ volumeId: 'root', path: '/x/photos' })
    const { mirror, moveCursorByName, right, takeTo } = snapshotRow('/x/photos/README.md', false)
    right.whenLoadSettles.mockImplementation(() => {
      takeTo('right', '/somewhere')
      return Promise.resolve()
    })
    mirror.copyPathBetweenPanes({ source: 'left', target: 'right' })
    await flush()
    expect(moveCursorByName).not.toHaveBeenCalled()
  })

  it('mirrors nothing when the row is shown but its read was refused or rejected', async () => {
    const row = { name: 'sub', path: '/a/b/sub', isDirectory: true } as never
    for (const read of [() => Promise.resolve(null), () => Promise.reject(new Error('gone'))]) {
      const left = makePaneRef({ getCursorEntry: vi.fn(() => row), refreshCursorEntry: vi.fn(read) })
      const { mirror, navigate } = setup({
        refs: { left, right: makePaneRef() },
        pathByPane: { left: '/a/b', right: '/x' },
      })
      mirror.copyPathBetweenPanes({ source: 'left', target: 'right' })
      await flush()
      expect(navigate).not.toHaveBeenCalled()
    }
  })
})
