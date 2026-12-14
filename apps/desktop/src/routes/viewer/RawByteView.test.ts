import { describe, expect, it, vi } from 'vitest'
import { mount, tick, unmount } from 'svelte'
import RawByteView from './RawByteView.svelte'
import { QUIET_FOCUS_ATTRIBUTE } from './quiet-focus'
import type { ByteRange, RawByteViewAPI } from './raw-byte-view'

const viewerGetBytes = vi.fn((_range: ByteRange) => Promise.resolve([0, 0x41, 0x0a, 0xff]))

describe('RawByteView', () => {
  it('renders the original byte sequence in hex and character columns', async () => {
    const target = document.createElement('div')
    document.body.appendChild(target)
    const instance = mount(RawByteView, {
      target,
      props: {
        readBytes: viewerGetBytes,
        fileName: 'sample.bin',
        totalBytes: 4,
        mode: 'hex',
        initialOffset: 0,
        onOffsetChange: () => {},
      },
    })

    await vi.waitFor(async () => {
      await tick()
      expect(target.querySelector('.raw-hex')?.textContent.trimEnd()).toBe('00 41 0A FF')
    })
    expect(target.querySelector('.raw-characters')?.textContent).toBe('·A·ÿ')
    expect(viewerGetBytes).toHaveBeenCalledWith({ offset: 0, count: 16 })

    await unmount(instance)
  })

  // The view focuses itself so the scroll keys work, often right after the `2` / `3` that
  // switched to it, which WebKit would ring as keyboard focus (#761). Tab focus still rings.
  it('takes focus on mount without the focus ring', async () => {
    const target = document.createElement('div')
    document.body.appendChild(target)
    const instance = mount(RawByteView, {
      target,
      props: {
        readBytes: viewerGetBytes,
        fileName: 'sample.bin',
        totalBytes: 4,
        mode: 'hex',
        initialOffset: 0,
        onOffsetChange: () => {},
      },
    })
    await tick()
    const view = target.querySelector<HTMLElement>('.raw-byte-view')
    expect(document.activeElement).toBe(view)
    expect(view?.hasAttribute(QUIET_FOCUS_ATTRIBUTE)).toBe(true)

    await unmount(instance)
    target.remove()
  })

  it('keeps the previous rows on screen while the next chunk is still loading', async () => {
    const getBytes = viewerGetBytes
    getBytes.mockImplementation(({ offset, count }) =>
      Promise.resolve(Array.from({ length: count }, (_, i) => (offset + i) % 256)),
    )
    const target = document.createElement('div')
    document.body.appendChild(target)
    const instance = mount(RawByteView, {
      target,
      props: {
        readBytes: viewerGetBytes,
        fileName: 'big.bin',
        totalBytes: 16 * 200,
        mode: 'hex',
        initialOffset: 0,
        onOffsetChange: () => {},
      },
    })
    await vi.waitFor(async () => {
      await tick()
      expect(target.querySelectorAll('.raw-row').length).toBeGreaterThan(0)
    })

    getBytes.mockImplementation(() => new Promise(() => {}))
    const view = target.querySelector<HTMLElement>('.raw-byte-view')
    if (!view) throw new Error('no raw view')
    view.scrollTop = 20 * 50
    view.dispatchEvent(new Event('scroll'))
    await tick()

    expect(target.querySelectorAll('.raw-row').length).toBeGreaterThan(0)
    await unmount(instance)
  })

  it('steps whole rows by wheel and keys when the file is too big for a natural scrollbar', async () => {
    viewerGetBytes.mockImplementation(() => Promise.resolve([]))
    const offsets: number[] = []
    const target = document.createElement('div')
    document.body.appendChild(target)
    const instance = mount(RawByteView, {
      target,
      props: {
        readBytes: viewerGetBytes,
        fileName: 'huge.bin',
        totalBytes: 50_000_000_000,
        mode: 'hex',
        initialOffset: 0,
        onOffsetChange: (offset: number) => offsets.push(offset),
      },
    })
    await tick()
    const view = target.querySelector<HTMLElement>('.raw-byte-view')
    if (!view) throw new Error('no raw view')

    view.dispatchEvent(new WheelEvent('wheel', { deltaY: 20, deltaMode: 0, cancelable: true }))
    await tick()
    expect(offsets[offsets.length - 1]).toBe(16)

    view.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', cancelable: true, bubbles: true }))
    await tick()
    expect(offsets[offsets.length - 1]).toBe(32)

    await unmount(instance)
  })

  it('marks the bytes the compare says differ and leaves matching ones plain, in one read', async () => {
    const readCompared = vi.fn(() => Promise.resolve({ bytes: [1, 2, 3], differs: [0b010] }))
    const target = document.createElement('div')
    document.body.appendChild(target)
    const instance = mount(RawByteView, {
      target,
      props: {
        readCompared,
        fileName: 'a.bin',
        totalBytes: 3,
        mode: 'hex',
        initialOffset: 0,
        onOffsetChange: () => {},
      },
    })
    await vi.waitFor(async () => {
      await tick()
      expect(target.querySelectorAll('.raw-hex .raw-cell').length).toBe(3)
    })
    const marked = [...target.querySelectorAll('.raw-hex .raw-cell')].map((c) => c.classList.contains('differs'))
    expect(marked).toEqual([false, true, false])
    expect(target.querySelector('.raw-hex')?.textContent.trimEnd()).toBe('01 02 03')
    expect(readCompared).toHaveBeenCalledTimes(1)
    await unmount(instance)
  })

  it('scrollToOffset moves the top row without reporting an offset change', async () => {
    viewerGetBytes.mockImplementation(({ offset, count }) =>
      Promise.resolve(Array.from({ length: count }, (_, i) => (offset + i) % 256)),
    )
    const offsets: number[] = []
    const target = document.createElement('div')
    document.body.appendChild(target)
    const instance = mount(RawByteView, {
      target,
      props: {
        readBytes: viewerGetBytes,
        fileName: 'big.bin',
        totalBytes: 16 * 500,
        mode: 'hex',
        initialOffset: 0,
        onOffsetChange: (offset: number) => offsets.push(offset),
      },
    })
    await tick()
    viewerGetBytes.mockClear()
    const view = instance as unknown as RawByteViewAPI
    view.scrollToOffset(16 * 100 + 5)
    await vi.waitFor(async () => {
      await tick()
      expect(viewerGetBytes).toHaveBeenCalled()
    })
    // The fetch window starts 16 rows above the (row-aligned) top row.
    expect(viewerGetBytes.mock.calls[viewerGetBytes.mock.calls.length - 1][0].offset).toBe(16 * 84)
    expect(offsets).toEqual([])
    await unmount(instance)
  })

  it('marks a byte search’s matches in both columns, the current one apart', async () => {
    viewerGetBytes.mockImplementation(() => Promise.resolve([0x00, 0x50, 0x4b, 0x03, 0x04, 0x41]))
    const target = document.createElement('div')
    document.body.appendChild(target)
    const instance = mount(RawByteView, {
      target,
      props: {
        readBytes: viewerGetBytes,
        fileName: 'archive.zip',
        totalBytes: 6,
        mode: 'hex',
        initialOffset: 0,
        onOffsetChange: () => {},
        matches: { offsets: [1, 4], length: 2, current: 1 },
      },
    })
    await vi.waitFor(async () => {
      await tick()
      expect(target.querySelectorAll('.raw-hex mark')).toHaveLength(2)
    })
    const hexMarks = [...target.querySelectorAll('.raw-hex mark')]
    expect(hexMarks.map((mark) => [mark.textContent, mark.classList.contains('current')])).toEqual([
      ['50 4B', false],
      ['04 41', true],
    ])
    expect([...target.querySelectorAll('.raw-characters mark')].map((mark) => mark.textContent)).toEqual(['PK', '·A'])
    // The marked row still reads as the same bytes.
    expect(target.querySelector('.raw-hex')?.textContent.trimEnd()).toBe('00 50 4B 03 04 41')
    await unmount(instance)
  })

  it('revealOffset brings a match’s row into view and reports the new offset', async () => {
    viewerGetBytes.mockImplementation(({ offset, count }) =>
      Promise.resolve(Array.from({ length: count }, (_, i) => (offset + i) % 256)),
    )
    const offsets: number[] = []
    const target = document.createElement('div')
    document.body.appendChild(target)
    const instance = mount(RawByteView, {
      target,
      props: {
        readBytes: viewerGetBytes,
        fileName: 'big.bin',
        totalBytes: 16 * 500,
        mode: 'hex',
        initialOffset: 0,
        onOffsetChange: (offset: number) => offsets.push(offset),
      },
    })
    await tick()
    const view = instance as unknown as RawByteViewAPI
    view.revealOffset(16 * 100 + 5)
    expect(offsets.at(-1)).toBe(16 * 100)
    // Already on screen: left where it is.
    view.revealOffset(16 * 100 + 9)
    expect(offsets).toHaveLength(1)
    await unmount(instance)
  })
})
