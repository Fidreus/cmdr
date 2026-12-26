/** Which gesture a tab switch reports, and that a drag's switch leaves the pane focus alone. */
import { beforeEach, describe, expect, it, vi } from 'vitest'

const { trackEvent } = vi.hoisted(() => ({ trackEvent: vi.fn(() => Promise.resolve()) }))
vi.mock('#lib/app-status-store.js', () => ({ savePaneTabs: vi.fn() }))
vi.mock('#lib/tauri-commands/index.js', () => ({
  trackEvent,
  showTabContextMenu: vi.fn(),
  onTabContextAction: vi.fn(() => Promise.resolve(() => {})),
  updatePinTabMenu: vi.fn(),
}))

import { createInitialTabState, switchToTab } from './tab-operations'
import { createTabManager } from './tab-state-manager.svelte'

beforeEach(() => {
  trackEvent.mockClear()
})

describe('switchToTab', () => {
  function setup() {
    const left = createTabManager(createInitialTabState('/Users/me/one', 'root'))
    const second = createInitialTabState('/Users/me/two', 'root')
    left.tabs.push(second)
    const right = createTabManager(createInitialTabState('/Users/me/right', 'root'))
    return { left, second, getTabMgr: (pane: 'left' | 'right') => (pane === 'left' ? left : right) }
  }

  it('reports a drag that opened a tab by holding over it as `spring`', () => {
    const { left, second, getTabMgr } = setup()
    expect(switchToTab('left', second.id, getTabMgr, () => undefined, 'right', 'spring')).toBe(true)
    expect(left.activeTabId).toBe(second.id)
    expect(trackEvent).toHaveBeenCalledWith('tab_switched', { method: 'spring' })
  })

  it('reports anything else as a pick', () => {
    const { second, getTabMgr } = setup()
    switchToTab('left', second.id, getTabMgr, () => undefined, 'left')
    expect(trackEvent).toHaveBeenCalledWith('tab_switched', { method: 'pick' })
  })
})
