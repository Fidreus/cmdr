import { describe, it, expect, vi, beforeEach, afterEach, onTestFinished } from 'vitest'
import { mount, tick, unmount } from 'svelte'

import ViewerToolbar from './ViewerToolbar.svelte'
import type { EncodingChoice, FileEncoding, ViewerContentKind } from '#lib/ipc/bindings.js'
import type { ViewerDisplayMode } from './viewer-view-mode'
import { withPlatform } from '#lib/platform/test-platform.js'

const choices: EncodingChoice[] = [
  { encoding: 'utf8', label: 'UTF-8', group: 'unicode' },
  { encoding: 'utf16Le', label: 'UTF-16 LE', group: 'unicode' },
  { encoding: 'windows1252', label: 'Western (Windows-1252)', group: 'western' },
]

beforeEach(() => {
  document.body.innerHTML = ''
})

/** The toolbar renders two `ui/Select`s; find a trigger by its aria-label. */
function triggerByLabel(target: HTMLElement, label: string): HTMLButtonElement | null {
  return (
    Array.from(target.querySelectorAll<HTMLButtonElement>('.select-trigger')).find(
      (t) => t.getAttribute('aria-label') === label,
    ) ?? null
  )
}

/**
 * The Ark `Select` for `label` renders every option in the DOM even closed. Its menu portals to
 * `document.body`, so it's found through the trigger's `aria-controls`, never under the trigger.
 */
function optionByValue(target: HTMLElement, label: string, value: string): HTMLElement | undefined {
  const contentId = triggerByLabel(target, label)?.getAttribute('aria-controls')
  const content = contentId ? document.getElementById(contentId) : null
  return content?.querySelector<HTMLElement>(`[data-part="item"][data-value="${value}"]`) ?? undefined
}

/** Ark's `Portal` mounts the menu on the tick after its own effect runs, so wait out both. */
async function settle(): Promise<void> {
  await tick()
  await tick()
}

interface MountOpts {
  fileName?: string
  kind?: ViewerContentKind
  mode?: ViewerDisplayMode
  lastMediaKind?: ViewerContentKind | null
  currentEncoding?: FileEncoding
  detectedEncoding?: FileEncoding
  isIndexing?: boolean
  tailMode?: boolean
  onModeChange?: (mode: ViewerDisplayMode) => void
  onEncodingChange?: (encoding: FileEncoding) => void
  onToggleTail?: () => void
  /** The search button's props, each defaulted on its own. */
  search?: Partial<{ canSearch: boolean; searchOpen: boolean; onToggleSearch: () => void }>
}

function defaultMode(kind?: ViewerContentKind): ViewerDisplayMode {
  return kind === 'image' || kind === 'pdf' ? 'media' : 'text'
}

function mountToolbar(opts: MountOpts = {}) {
  const target = document.createElement('div')
  document.body.appendChild(target)
  const instance = mount(ViewerToolbar, {
    target,
    props: {
      fileName: opts.fileName ?? 'example.txt',
      filePath: `/Users/demo/Documents/${opts.fileName ?? 'example.txt'}`,
      kind: opts.kind ?? 'text',
      mode: opts.mode ?? defaultMode(opts.kind),
      lastMediaKind: opts.lastMediaKind ?? null,
      currentEncoding: opts.currentEncoding ?? 'utf8',
      detectedEncoding: opts.detectedEncoding ?? 'utf8',
      encodingChoices: choices,
      isIndexing: opts.isIndexing ?? false,
      tailMode: opts.tailMode ?? false,
      onModeChange: opts.onModeChange ?? (() => {}),
      onEncodingChange: opts.onEncodingChange ?? (() => {}),
      onToggleTail: opts.onToggleTail ?? (() => {}),
      ...{ canSearch: true, searchOpen: false, onToggleSearch: () => {}, ...opts.search },
    },
  })
  return { target, instance }
}

describe('ViewerToolbar', () => {
  it('renders the filename, pickers, and tail toggle', async () => {
    const { target, instance } = mountToolbar({ fileName: 'notes.md' })
    await tick()

    const header = target.querySelector('header.viewer-toolbar')
    expect(header).not.toBeNull()
    expect(target.querySelector('.viewer-toolbar-title')?.textContent).toBe('notes.md')
    expect(triggerByLabel(target, 'View mode')).not.toBeNull()
    expect(triggerByLabel(target, 'Encoding')).not.toBeNull()
    expect(target.querySelector('button[role="switch"]')).not.toBeNull()

    void unmount(instance)
  })

  it('preserves the data-tauri-drag-region attribute on the header so window dragging works', async () => {
    const { target, instance } = mountToolbar()
    await tick()

    const header = target.querySelector('header.viewer-toolbar')
    expect(header?.hasAttribute('data-tauri-drag-region')).toBe(true)

    void unmount(instance)
  })

  it('reflects tail mode via aria-checked and the active class', async () => {
    const { target, instance } = mountToolbar({ tailMode: true })
    await tick()

    const toggle = target.querySelector('button[role="switch"]') as HTMLButtonElement
    expect(toggle.getAttribute('aria-checked')).toBe('true')
    expect(toggle.classList.contains('active')).toBe(true)

    void unmount(instance)
  })

  it('calls onToggleTail when the tail button is clicked', async () => {
    const onToggleTail = vi.fn()
    const { target, instance } = mountToolbar({ onToggleTail })
    await tick()

    const toggle = target.querySelector('button[role="switch"]') as HTMLButtonElement
    toggle.click()
    await tick()

    expect(onToggleTail).toHaveBeenCalledTimes(1)

    void unmount(instance)
  })

  it('toggles the find bar from the search button, for people who don’t know ⌘F', async () => {
    const onToggleSearch = vi.fn()
    const closed = mountToolbar({ search: { onToggleSearch } })
    await tick()

    const button = closed.target.querySelector<HTMLButtonElement>('button[aria-pressed]')
    expect(button).not.toBeNull()
    button?.click()
    expect(onToggleSearch).toHaveBeenCalledTimes(1)
    void unmount(closed.instance)

    // A second click on the open bar's button is the same call: the page closes the bar.
    const open = mountToolbar({ search: { searchOpen: true, onToggleSearch } })
    await tick()
    open.target.querySelector<HTMLButtonElement>('button[aria-pressed]')?.click()
    expect(onToggleSearch).toHaveBeenCalledTimes(2)
    void unmount(open.instance)
  })

  it('shows the search button pressed while the bar is open, and disabled where nothing can be searched', async () => {
    const closed = mountToolbar()
    await tick()
    expect(closed.target.querySelector('button[aria-pressed]')?.getAttribute('aria-pressed')).toBe('false')
    void unmount(closed.instance)

    const open = mountToolbar({ search: { searchOpen: true } })
    await tick()
    const pressed = open.target.querySelector('button[aria-pressed]')
    expect(pressed?.classList.contains('active')).toBe(true)
    expect(pressed?.getAttribute('aria-pressed')).toBe('true')
    void unmount(open.instance)

    const media = mountToolbar({ kind: 'image', search: { canSearch: false } })
    await tick()
    expect(media.target.querySelector<HTMLButtonElement>('button[aria-pressed]')?.disabled).toBe(true)
    void unmount(media.instance)
  })

  describe('Search and Tail wear their label and key on the button', () => {
    /** Each toggle's visible label and key chip, in toolbar order. */
    function faces(target: HTMLElement) {
      return Array.from(target.querySelectorAll<HTMLButtonElement>('.viewer-toolbar-toggle')).map((button) => ({
        label: button.querySelector(':scope > span:not(.viewer-toolbar-key)')?.textContent,
        key: button.querySelector('.viewer-toolbar-key kbd')?.textContent,
      }))
    }

    it('shows Search with ⌘F, then Tail with F in the corner, on macOS', async () => {
      onTestFinished(withPlatform('macos'))
      const { target, instance } = mountToolbar()
      await tick()
      expect(faces(target)).toEqual([
        { label: 'Search', key: '⌘F' },
        { label: 'Tail', key: 'F' },
      ])
      // Tail is the group's last control: nothing but the indexing note may follow it.
      const pickers = target.querySelector('.viewer-toolbar-pickers')
      expect(pickers?.lastElementChild?.getAttribute('role')).toBe('switch')
      void unmount(instance)
    })

    it('spells the search key the platform’s way elsewhere', async () => {
      onTestFinished(withPlatform('windows'))
      const { target, instance } = mountToolbar()
      await tick()
      expect(faces(target)[0]).toEqual({ label: 'Search', key: 'Ctrl+F' })
      void unmount(instance)
    })

    it('names each button by its visible word alone, with the key on aria-keyshortcuts', async () => {
      onTestFinished(withPlatform('macos'))
      const { target, instance } = mountToolbar()
      await tick()
      const search = target.querySelector<HTMLButtonElement>('button[aria-pressed]')
      const tail = target.querySelector<HTMLButtonElement>('button[role="switch"]')
      // No aria-label: the visible word is the name (WCAG 2.5.3), and the chip stays out of it.
      expect(search?.hasAttribute('aria-label')).toBe(false)
      expect(tail?.hasAttribute('aria-label')).toBe(false)
      expect(search?.querySelector('.viewer-toolbar-key')?.getAttribute('aria-hidden')).toBe('true')
      expect(tail?.querySelector('.viewer-toolbar-key')?.getAttribute('aria-hidden')).toBe('true')
      expect(search?.getAttribute('aria-keyshortcuts')).toBe('Meta+F')
      expect(tail?.getAttribute('aria-keyshortcuts')).toBe('F')
      void unmount(instance)
    })
  })

  describe('tooltips name the shortcut', () => {
    beforeEach(() => {
      vi.useFakeTimers()
    })
    afterEach(() => {
      vi.useRealTimers()
    })

    async function tooltipOf(selector: string): Promise<string> {
      onTestFinished(withPlatform('macos'))
      const { target, instance } = mountToolbar()
      await tick()
      target.querySelector(selector)?.dispatchEvent(new MouseEvent('mouseenter'))
      vi.advanceTimersByTime(1000)
      const tip = document.querySelector('.cmdr-tooltip')
      const text = `${tip?.querySelector('.cmdr-tooltip-text')?.textContent ?? ''} | ${tip?.querySelector('.cmdr-tooltip-kbd')?.textContent ?? ''}`
      target.querySelector(selector)?.dispatchEvent(new MouseEvent('mouseleave'))
      void unmount(instance)
      return text
    }

    it('search: "Search" with ⌘F', async () => {
      expect(await tooltipOf('button[aria-pressed]')).toBe('Search | ⌘F')
    })

    it('tail: its tooltip with F', async () => {
      expect(await tooltipOf('button[role="switch"]')).toBe('Auto-follow file changes | F')
    })
  })

  it('calls onEncodingChange when the user picks a different encoding', async () => {
    const onEncodingChange = vi.fn()
    const { target, instance } = mountToolbar({ onEncodingChange })
    await settle()

    // Open the encoding listbox, then pick UTF-16 LE (Ark routes selection only
    // while the content is open).
    triggerByLabel(target, 'Encoding')?.click()
    await tick()
    optionByValue(target, 'Encoding', 'utf16Le')?.click()
    await tick()

    expect(onEncodingChange).toHaveBeenCalledWith('utf16Le')

    void unmount(instance)
  })

  it('shows the reindexing indicator and disables the encoding picker while indexing', async () => {
    const { target, instance } = mountToolbar({ isIndexing: true })
    await tick()

    const indicator = target.querySelector('.viewer-toolbar-indexing')
    expect(indicator).not.toBeNull()
    expect(indicator?.getAttribute('role')).toBe('status')
    expect(triggerByLabel(target, 'Encoding')?.hasAttribute('data-disabled')).toBe(true)

    void unmount(instance)
  })

  it('keeps the text-only controls (encoding, tail) present but disabled in media mode', async () => {
    const { target, instance } = mountToolbar({ kind: 'image' })
    await tick()

    // The toolbar stays consistent across modes: same controls, same places. Encoding
    // and tail are text-only, so in media mode they render disabled rather than hidden.
    expect(triggerByLabel(target, 'View mode')).not.toBeNull()
    expect(triggerByLabel(target, 'Encoding')?.hasAttribute('data-disabled')).toBe(true)
    const tail = target.querySelector<HTMLButtonElement>('button[role="switch"]')
    expect(tail).not.toBeNull()
    expect(tail?.disabled).toBe(true)

    void unmount(instance)
  })

  it('switches a media file to text', async () => {
    const onModeChange = vi.fn()
    const { target, instance } = mountToolbar({ kind: 'pdf', onModeChange })
    await settle()

    triggerByLabel(target, 'View mode')?.click()
    await tick()
    optionByValue(target, 'View mode', 'text')?.click()
    await tick()

    expect(onModeChange).toHaveBeenCalledWith('text')

    void unmount(instance)
  })

  it('returns to rendered media from text', async () => {
    const onModeChange = vi.fn()
    const { target, instance } = mountToolbar({ kind: 'text', lastMediaKind: 'image', onModeChange })
    await settle()

    triggerByLabel(target, 'View mode')?.click()
    await tick()
    optionByValue(target, 'View mode', 'media')?.click()
    await tick()

    expect(onModeChange).toHaveBeenCalledWith('media')

    void unmount(instance)
  })
})
