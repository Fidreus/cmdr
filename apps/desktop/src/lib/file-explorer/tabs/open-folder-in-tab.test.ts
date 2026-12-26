/**
 * Opening a folder row in a new tab of its pane: the right-click menu's "Open in new tab" and a
 * middle click (#160). Where the tab lands, whether it becomes active, what it remembers, and
 * which rows have no tab to open.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest'

const { savePaneTabsSpy, trackEventSpy, resolveLocationSpy, toastSpy } = vi.hoisted(() => ({
  toastSpy: vi.fn<(...args: unknown[]) => void>(),
  savePaneTabsSpy: vi.fn<(pane: string, tabs: unknown) => Promise<void>>(() => Promise.resolve()),
  trackEventSpy: vi.fn<(name: string, props: Record<string, unknown>) => Promise<void>>(() => Promise.resolve()),
  resolveLocationSpy: vi.fn<(path: string) => Promise<{ volumeId: string; path: string } | null>>(),
}))

vi.mock('#lib/app-status-store.js', () => ({ savePaneTabs: savePaneTabsSpy }))
vi.mock('#lib/tauri-commands/index.js', () => ({
  showTabContextMenu: vi.fn(),
  onTabContextAction: vi.fn(() => Promise.resolve(() => {})),
  updatePinTabMenu: vi.fn(() => Promise.resolve()),
  trackEvent: trackEventSpy,
}))
vi.mock('../navigation/navigate-and-select', () => ({ resolveLocationOrToast: resolveLocationSpy }))
vi.mock('#lib/ui/toast/index.js', () => ({ addToastForPane: toastSpy }))

import { folderTabLocation, openCursorFolderInOtherPaneTab, openLocationInNewTab } from './open-folder-in-tab'
import type { FilePaneAPI } from '../pane/types'
import { createInitialTabState } from './tab-operations'
import { createTabManager, getActiveTab, MAX_TABS_PER_PANE, type TabManager } from './tab-state-manager.svelte'
import type { FileEntry } from '../types'

function managerOf(ids: string[], active: string = ids[0]): TabManager {
  const tabs = ids.map((id) => ({ ...createInitialTabState(`/Users/test/${id}`, 'root'), id }))
  const mgr = createTabManager(tabs[0])
  for (const tab of tabs.slice(1)) mgr.tabs.push(tab)
  mgr.activeTabId = active
  return mgr
}

function folder(path: string, extra: Partial<FileEntry> = {}): FileEntry {
  return { name: path.split('/').pop() ?? '', path, isDirectory: true, ...extra } as FileEntry
}

const target = { volumeId: 'root', path: '/Users/test/b/photos' }

beforeEach(() => {
  savePaneTabsSpy.mockClear()
  trackEventSpy.mockClear()
  resolveLocationSpy.mockReset()
  toastSpy.mockClear()
})

describe('openLocationInNewTab', () => {
  it('opens the folder in a tab right after the active one and switches to it', () => {
    const mgr = managerOf(['a', 'b', 'c'], 'b')
    const opened = openLocationInNewTab({
      pane: 'left',
      location: target,
      getTabMgr: () => mgr,
      background: false,
      cursorFilename: 'photos',
    })

    expect(opened).toBe(true)
    expect(mgr.tabs.map((t) => t.id).slice(0, 2)).toEqual(['a', 'b'])
    const tab = mgr.tabs[2]
    expect(tab).toMatchObject({ volumeId: 'root', path: '/Users/test/b/photos', pinned: false })
    expect(tab.history.stack).toEqual([{ volumeId: 'root', path: '/Users/test/b/photos' }])
    expect(mgr.activeTabId).toBe(tab.id)
    // The tab it left keeps its cursor on the folder, so coming back lands there.
    expect(mgr.tabs[1].cursorFilename).toBe('photos')
    expect(savePaneTabsSpy).toHaveBeenCalledOnce()
    expect(trackEventSpy).toHaveBeenCalledWith('tab_opened', { source: 'folder', outcome: 'opened', open_tabs: 4 })
  })

  it('leaves the active tab active for a background open', () => {
    const mgr = managerOf(['a', 'b'], 'a')
    openLocationInNewTab({ pane: 'right', location: target, getTabMgr: () => mgr, background: true })
    expect(mgr.activeTabId).toBe('a')
    expect(mgr.tabs[1].path).toBe('/Users/test/b/photos')
    expect(mgr.tabs[2].id).toBe('b')
  })

  it('refuses at the tab limit and says so in the pane, like ⌘T', () => {
    const mgr = managerOf(Array.from({ length: MAX_TABS_PER_PANE }, (_, i) => `x${String(i)}`))
    const opened = openLocationInNewTab({ pane: 'left', location: target, getTabMgr: () => mgr, background: false })
    expect(opened).toBe(false)
    expect(mgr.tabs).toHaveLength(MAX_TABS_PER_PANE)
    expect(getActiveTab(mgr).id).toBe('x0')
    expect(toastSpy).toHaveBeenCalledWith('left', 'Tab limit reached', { level: 'warn' })
    expect(trackEventSpy).toHaveBeenCalledWith('tab_opened', {
      source: 'folder',
      outcome: 'atCap',
      open_tabs: MAX_TABS_PER_PANE,
    })
  })
})

describe('folderTabLocation', () => {
  const pane = { volumeId: 'root', isSearchResults: false }

  it('opens a folder row on the pane’s own volume', async () => {
    expect(await folderTabLocation(folder('/Users/test/photos'), pane)).toEqual({
      volumeId: 'root',
      path: '/Users/test/photos',
    })
  })

  it('follows a redirect, as Enter does', async () => {
    const row = folder('/Users/test/wt', { redirectToPath: '/Users/test/elsewhere' })
    expect(await folderTabLocation(row, pane)).toEqual({ volumeId: 'root', path: '/Users/test/elsewhere' })
  })

  it('resolves a search result’s real volume', async () => {
    resolveLocationSpy.mockResolvedValue({ volumeId: 'usb', path: '/Volumes/USB/photos' })
    const location = await folderTabLocation(folder('/Volumes/USB/photos'), {
      volumeId: 'search-results',
      isSearchResults: true,
    })
    expect(resolveLocationSpy).toHaveBeenCalledWith('/Volumes/USB/photos')
    expect(location).toEqual({ volumeId: 'usb', path: '/Volumes/USB/photos' })
  })

  it('has no tab for a file, the Servers list, or a `..` row with no parent yet', async () => {
    expect(await folderTabLocation({ ...folder('/Users/test/a.txt'), isDirectory: false }, pane)).toBeNull()
    expect(await folderTabLocation(folder('smb://nas'), { volumeId: 'network', isSearchResults: false })).toBeNull()
    expect(await folderTabLocation({ ...folder(''), name: '..' }, pane)).toBeNull()
  })
})

describe('openCursorFolderInOtherPaneTab', () => {
  function panes(location: { volumeId: string; path: string } | null, targetTabs = managerOf(['r'])) {
    const sourceTabs = managerOf(['l'])
    const refs = {
      left: { getCursorFolderTabLocation: vi.fn(() => Promise.resolve(location)), getFilenameUnderCursor: () => 'src' },
      right: { getCursorFolderTabLocation: vi.fn(), getFilenameUnderCursor: () => 'own-row' },
    }
    return {
      sourceTabs,
      targetTabs,
      open: (source: 'left' | 'right') =>
        openCursorFolderInOtherPaneTab({
          source,
          getPaneRef: (pane) => refs[pane] as unknown as FilePaneAPI,
          getTabMgr: (pane) => (pane === 'left' ? sourceTabs : targetTabs),
        }),
    }
  }

  it('opens the source’s cursor folder in a tab of the other pane, which remembers its own row', async () => {
    const { sourceTabs, targetTabs, open } = panes(target)
    await open('left')

    expect(sourceTabs.tabs).toHaveLength(1)
    expect(targetTabs.tabs).toHaveLength(2)
    expect(targetTabs.tabs[1]).toMatchObject(target)
    expect(targetTabs.activeTabId).toBe(targetTabs.tabs[1].id)
    expect(targetTabs.tabs[0].cursorFilename).toBe('own-row')
    expect(savePaneTabsSpy).toHaveBeenCalledWith('right', expect.anything())
  })

  it('says the tab limit on the TARGET pane', async () => {
    const full = managerOf(Array.from({ length: MAX_TABS_PER_PANE }, (_, i) => `r${String(i)}`))
    const { open } = panes(target, full)
    await open('left')
    expect(full.tabs).toHaveLength(MAX_TABS_PER_PANE)
    expect(toastSpy).toHaveBeenCalledWith('right', 'Tab limit reached', { level: 'warn' })
  })

  it('does nothing on a row with no tab to open', async () => {
    const { targetTabs, open } = panes(null)
    await open('left')
    expect(targetTabs.tabs).toHaveLength(1)
    expect(savePaneTabsSpy).not.toHaveBeenCalled()
  })
})

describe('folderTabLocation on `..`', () => {
  it('is the parent folder', async () => {
    const row = { ...folder('/Users/test'), name: '..' }
    expect(await folderTabLocation(row, { volumeId: 'root', isSearchResults: false })).toEqual({
      volumeId: 'root',
      path: '/Users/test',
    })
  })
})
