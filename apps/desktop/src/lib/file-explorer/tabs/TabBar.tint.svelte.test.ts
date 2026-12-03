import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushSync, mount, unmount } from 'svelte'

/**
 * A tab on a tinted volume (Settings > Colors and formats > Pane tints) wears that tint, the
 * active one and the background ones alike, and follows the setting and the tab's own location
 * live (#1616). Readability on every tint is gated by `scripts/check-a11y-contrast/tab_tint_states.go`.
 */

const subscribers = new Map<string, (value: unknown) => void>()
const settings = new Map<string, string>()

vi.mock('#lib/settings/settings-store.js', () => ({
  getSetting: vi.fn((id: string) => settings.get(id) ?? 'none'),
  setSetting: vi.fn((id: string, value: string) => {
    settings.set(id, value)
    subscribers.get(id)?.(value)
    return Promise.resolve()
  }),
  resetSetting: vi.fn(),
  isModified: vi.fn(() => false),
  onSpecificSettingChange: vi.fn((id: string, cb: (value: unknown) => void) => {
    subscribers.set(id, cb)
    return () => subscribers.delete(id)
  }),
  onSettingChange: vi.fn(() => () => {}),
}))

vi.mock('#lib/utils/webkit-compat.js', () => ({ hasColorMix: true, logWebkitCompat: vi.fn() }))

vi.mock('#lib/stores/volume-store.svelte.js', () => ({
  getVolumes: () => [
    { id: 'root', name: 'Macintosh HD', path: '/', category: 'main_volume', fsType: 'apfs' },
    { id: 'smb-testnas', name: 'testnas.local', path: '/Volumes/share', category: 'network', fsType: 'smbfs' },
  ],
}))

import TabBar from './TabBar.svelte'
import { createTabDragController } from './tab-drag-controller.svelte'
import { cleanupVolumeTints, initVolumeTints } from '#lib/file-explorer/pane/volume/volume-tint.svelte.js'
import { setSetting } from '#lib/settings/settings-store.js'
import type { TabState } from './tab-types'

const noop = () => {}

function makeTab(id: string, volumeId: string, path: string): TabState {
  return {
    id,
    path,
    volumeId,
    history: { stack: [{ volumeId, path }], currentIndex: 0 },
    sortBy: 'name',
    sortOrder: 'ascending',
    viewMode: 'full',
    pinned: false,
    cursorFilename: null,
    unreachable: null,
  }
}

let tabs = $state<TabState[]>([])
let component: ReturnType<typeof mount> | undefined

function mountBar(initial: TabState[], activeTabId: string): HTMLElement {
  tabs = initial
  const target = document.createElement('div')
  document.body.appendChild(target)
  const drag = createTabDragController({ getTabs: () => tabs, maxTabs: 10, onDrop: noop })
  component = mount(TabBar, {
    target,
    props: {
      get tabs() {
        return tabs
      },
      activeTabId,
      paneId: 'left',
      isPaneFocused: true,
      maxTabs: 10,
      drag: drag.forPane('left'),
      onTabSwitch: noop,
      onTabClose: noop,
      onTabMiddleClick: noop,
      onNewTab: noop,
      onContextMenu: noop,
      onPaneFocus: noop,
    },
  })
  flushSync()
  return target
}

function tabEl(target: HTMLElement, index: number): HTMLElement {
  return target.querySelectorAll<HTMLElement>('[role="tab"]')[index]
}

beforeEach(() => {
  settings.clear()
  subscribers.clear()
  document.body.innerHTML = ''
})

afterEach(() => {
  if (component) void unmount(component)
  component = undefined
  cleanupVolumeTints()
})

describe('TabBar volume tints', () => {
  it('tints only the tabs on a tinted volume, background tabs included', () => {
    settings.set('appearance.tintSmb', 'teal')
    initVolumeTints()
    const target = mountBar(
      [makeTab('t1', 'root', '/Users/test'), makeTab('t2', 'smb-testnas', '/Volumes/share')],
      't1',
    )

    const local = tabEl(target, 0)
    const server = tabEl(target, 1)
    expect(local.dataset.tint).toBeUndefined()
    expect(local.style.getPropertyValue('--color-tab-surface-inactive')).toBe('')
    expect(server.dataset.tint).toBe('teal')
    expect(server.style.getPropertyValue('--color-tab-surface-inactive')).toContain('var(--color-tint-teal)')
    expect(server.style.getPropertyValue('--color-tab-surface-inactive')).toContain('var(--color-bg-tab-inactive)')
    expect(server.style.getPropertyValue('--color-tab-surface-active')).toContain('var(--color-bg-secondary)')
  })

  it('tints the active tab too', () => {
    settings.set('appearance.tintLocal', 'amber')
    initVolumeTints()
    const target = mountBar([makeTab('t1', 'root', '/Users/test'), makeTab('t2', 'root', '/tmp')], 't1')
    expect(tabEl(target, 0).dataset.tint).toBe('amber')
    expect(tabEl(target, 0).classList.contains('active')).toBe(true)
  })

  it('follows a tint setting change live', () => {
    initVolumeTints()
    const target = mountBar(
      [makeTab('t1', 'root', '/Users/test'), makeTab('t2', 'smb-testnas', '/Volumes/share')],
      't1',
    )
    expect(tabEl(target, 1).dataset.tint).toBeUndefined()

    setSetting('appearance.tintSmb', 'pink')
    flushSync()
    expect(tabEl(target, 1).dataset.tint).toBe('pink')

    setSetting('appearance.tintSmb', 'none')
    flushSync()
    expect(tabEl(target, 1).dataset.tint).toBeUndefined()
  })

  it('follows the tab to a volume with another tint', () => {
    settings.set('appearance.tintSmb', 'blue')
    initVolumeTints()
    const target = mountBar([makeTab('t1', 'root', '/Users/test'), makeTab('t2', 'root', '/tmp')], 't1')
    expect(tabEl(target, 1).dataset.tint).toBeUndefined()

    tabs = [tabs[0], makeTab('t2', 'smb-testnas', '/Volumes/share')]
    flushSync()
    expect(tabEl(target, 1).dataset.tint).toBe('blue')
  })
})
