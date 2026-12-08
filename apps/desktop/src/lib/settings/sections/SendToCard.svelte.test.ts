/**
 * Tier-3 tests for `SendToCard.svelte`, the "Send to" card in Behavior › Opening files.
 *
 * The list lives in the backend, so what's pinned here is the list → rendering map (rows,
 * the empty state, a missing app), that a removal renders what the backend answered and is
 * announced with focus moved on, that a change made elsewhere (the Open with menu) lands
 * live, and that the card hides without the capability or under a search that misses it.
 *
 * The `#lib/tauri-commands` wrappers are mocked.
 */

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { mount, tick, unmount } from 'svelte'
import { withCapabilities } from '#lib/platform/test-platform.js'
import type { RuleApp } from '#lib/tauri-commands/index.js'
import type { SendToView } from '#lib/tauri-commands/index.js'

const ipc = vi.hoisted(() => ({
  sendToList: vi.fn(),
  sendToRemove: vi.fn(),
  onSendToChanged: vi.fn(),
}))
vi.mock('#lib/tauri-commands/index.js', async (importOriginal) => ({
  ...(await importOriginal<typeof import('#lib/tauri-commands/index.js')>()),
  ...ipc,
}))

// Hoisted: the card's import graph reads the platform while modules load.
vi.hoisted(() => {
  vi.stubGlobal('__CMDR_PLATFORM__', 'macos')
  vi.stubGlobal('__CMDR_CAPABILITIES__', { openWithRules: true })
})

import { clearSearchIndex } from '#lib/settings/settings-search.js'
import SendToCard from './SendToCard.svelte'

const VLC: RuleApp = {
  bundleId: 'org.videolan.vlc',
  path: '/Applications/VLC.app',
  displayName: 'VLC',
}
const CODE: RuleApp = {
  bundleId: 'com.example.code',
  path: '/Applications/Code.app',
  displayName: 'Code',
}
const GONE: RuleApp = {
  bundleId: 'com.example.gone',
  path: '/Applications/Gone.app',
  displayName: 'Gone',
}

function view(app: RuleApp, found = true): SendToView {
  return {
    app,
    resolvedPath: found ? app.path : null,
    icon: found ? 'data:image/webp;base64,AA' : null,
  }
}

let changed: ((apps: SendToView[]) => void) | null = null
let mounted: { target: HTMLElement; instance: ReturnType<typeof mount> } | undefined

async function settle(): Promise<void> {
  for (let i = 0; i < 4; i++) await tick()
}

async function mountCard(searchQuery = ''): Promise<HTMLElement> {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mounted = {
    target,
    instance: mount(SendToCard, { target, props: { searchQuery } }),
  }
  await settle()
  return target
}

function rowTexts(target: HTMLElement): string[] {
  return Array.from(target.querySelectorAll<HTMLElement>('.send-to-text')).map((el) =>
    el.textContent.replace(/\s+/g, ' ').trim(),
  )
}

function removeButtons(target: HTMLElement): HTMLButtonElement[] {
  return Array.from(target.querySelectorAll<HTMLButtonElement>('.send-to-actions button'))
}

function announced(): string {
  return document.querySelector('[data-live-announcer]')?.textContent ?? ''
}

beforeEach(() => {
  vi.clearAllMocks()
  clearSearchIndex()
  withCapabilities('openWithRules')
  changed = null
  ipc.sendToList.mockResolvedValue([view(VLC), view(CODE)])
  ipc.onSendToChanged.mockImplementation((onChange: (apps: SendToView[]) => void) => {
    changed = onChange
    return Promise.resolve(() => {})
  })
})

afterEach(() => {
  if (mounted) {
    void unmount(mounted.instance)
    mounted.target.remove()
    mounted = undefined
  }
  document.body.innerHTML = ''
})

describe('the app list', () => {
  it('shows each app with its icon and a Remove, with no Add button', async () => {
    const target = await mountCard()

    expect(rowTexts(target)).toEqual(['VLC', 'Code'])
    expect(target.querySelectorAll('.send-to-icon img')).toHaveLength(2)
    expect(removeButtons(target).map((b) => b.textContent.trim())).toEqual(['Remove', 'Remove'])
    expect(removeButtons(target)[0].getAttribute('aria-describedby')).toBe('send-to-app-0')
    expect(target.querySelector('.send-to-empty')).toBeNull()
    expect(target.querySelectorAll('button')).toHaveLength(2)
  })

  it('says how apps get here when there are none', async () => {
    ipc.sendToList.mockResolvedValue([])
    const target = await mountCard()

    expect(target.querySelector('.send-to-empty')?.textContent).toBe(
      'No apps yet. Pick one with Open with → Other…, and it shows here.',
    )
    expect(target.querySelector('.send-to-list')).toBeNull()
  })

  it('marks an app that is gone and falls back to a generic glyph', async () => {
    ipc.sendToList.mockResolvedValue([view(GONE, false)])
    const target = await mountCard()

    expect(target.querySelector('.send-to-missing')?.textContent.trim()).toBe('Gone isn’t installed')
    expect(target.querySelector('.send-to-icon img')).toBeNull()
    expect(target.querySelector('.send-to-icon svg, .send-to-icon .icon')).not.toBeNull()
  })

  it('follows a change made elsewhere, like the Open with menu', async () => {
    ipc.sendToList.mockResolvedValue([])
    const target = await mountCard()
    expect(target.querySelector('.send-to-empty')).not.toBeNull()

    changed?.([view(CODE), view(VLC)])
    await settle()

    expect(rowTexts(target)).toEqual(['Code', 'VLC'])
    expect(target.querySelector('.send-to-empty')).toBeNull()
  })

  it('prefers an event that landed before the first answer', async () => {
    let resolveList: (list: SendToView[]) => void = () => {}
    ipc.sendToList.mockReturnValue(new Promise<SendToView[]>((r) => (resolveList = r)))
    const target = await mountCard()
    changed?.([view(CODE)])
    resolveList([view(VLC)])
    await settle()

    expect(rowTexts(target)).toEqual(['Code'])
  })
})

describe('removing an app', () => {
  it('shows the backend’s list, announces it, and lands on the Remove now in that slot', async () => {
    ipc.sendToRemove.mockResolvedValue([view(CODE)])
    const target = await mountCard()

    removeButtons(target)[0].click()
    await settle()

    expect(ipc.sendToRemove).toHaveBeenCalledExactlyOnceWith(0)
    expect(rowTexts(target)).toEqual(['Code'])
    await vi.waitFor(() => {
      expect(announced()).toBe('Removed VLC from Send to.')
    })
    expect(document.activeElement).toBe(removeButtons(target)[0])
  })

  it('lands on the card heading when the last app goes', async () => {
    ipc.sendToList.mockResolvedValue([view(VLC)])
    ipc.sendToRemove.mockResolvedValue([])
    const target = await mountCard()

    removeButtons(target)[0].click()
    await settle()

    expect(target.querySelector('.send-to-empty')).not.toBeNull()
    expect(document.activeElement?.textContent.trim()).toBe('Send to')
  })

  it('does nothing visible when the app was already removed elsewhere', async () => {
    ipc.sendToRemove.mockRejectedValue(new Error('index out of range'))
    const target = await mountCard()

    removeButtons(target)[1].click()
    await settle()

    expect(rowTexts(target)).toEqual(['VLC', 'Code'])
    expect(announced()).toBe('')
  })
})

describe('visibility', () => {
  it('renders nothing where the OS has no Open with', async () => {
    withCapabilities()
    const target = await mountCard()

    expect(target.querySelector('section')).toBeNull()
    expect(ipc.sendToList).not.toHaveBeenCalled()
  })

  it('hides under a search that doesn’t reach it, and shows under one that does', async () => {
    const hidden = await mountCard('zoom')
    expect(hidden.querySelector('section')).toBeNull()
    clearSearchIndex()
    const shown = await mountCard('send to')
    expect(shown.querySelector('section#settings-send-to')).not.toBeNull()
  })
})
