/**
 * The text pane end to end over mocked IPC: the aligned rows reach the screen, each switch
 * re-lays out through `compareSetView` and refetches, a fold expands by id, the change keys and
 * buttons walk the changes and announce where they land, and the ruler jumps by fraction.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { mount, tick, unmount } from 'svelte'

const mocks = vi.hoisted(() => ({
  getRows: vi.fn(),
  setView: vi.fn(),
  findChange: vi.fn(),
}))

vi.mock('#lib/tauri-commands/index.js', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  compareGetRows: mocks.getRows,
  compareSetView: mocks.setView,
  compareFindChange: mocks.findChange,
}))

import CompareTextPane from './CompareTextPane.svelte'
import { _setLocaleForTests } from '#lib/intl/locale.js'
import { DEFAULT_COMPARE_VIEW, type CompareLayout, type CompareRow } from '#lib/tauri-commands/index.js'
import { cell, equalRow, layoutOf, openResultOf, row } from './compare-test-fixtures'

const TOTAL = 400

/** Row 5 is a fold; rows 120–122 are one change; everything else is equal. */
function rowAt(index: number): CompareRow {
  if (index === 5) return row('fold', null, null, { foldId: 9, hiddenLines: 40 })
  if (index >= 120 && index <= 122)
    return row('changed', cell(`old ${String(index)}`, index), cell(`new ${String(index)}`, index))
  return equalRow(`line ${String(index)}`, index)
}

function answerRows(): void {
  mocks.getRows.mockImplementation((_session: string, from: number, count: number) =>
    Promise.resolve({
      firstRow: from,
      rows: Array.from({ length: Math.min(count, TOTAL - from) }, (_, i) => rowAt(from + i)),
    }),
  )
}

const layout = (overrides: Partial<CompareLayout> = {}) => layoutOf({ totalRows: TOTAL, changes: 3, ...overrides })

let heightSpy: { mockRestore: () => void }

beforeEach(() => {
  document.body.innerHTML = ''
  _setLocaleForTests('en-US')
  for (const mock of Object.values(mocks)) mock.mockReset()
  answerRows()
  // jsdom lays nothing out: give the scroller a viewport.
  heightSpy = vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(314)
})

afterEach(() => {
  heightSpy.mockRestore()
  _setLocaleForTests(null)
})

async function mountPane(initial: CompareLayout = layout()) {
  const target = document.createElement('div')
  document.body.appendChild(target)
  const instance = mount(CompareTextPane, { target, props: { result: openResultOf(initial) } })
  await vi.waitFor(() => {
    expect(target.querySelector('.row:not(.placeholder)')).not.toBeNull()
  })
  return { target, instance }
}

const switchInput = (target: HTMLElement, label: string) =>
  [...target.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')].find((input) =>
    input.closest('label')?.textContent.includes(label),
  )

describe('CompareTextPane', () => {
  it('heads each column with its filename and encoding, and shows the totals', async () => {
    const { target, instance } = await mountPane()

    const headers = target.querySelectorAll('.file-header')
    expect(headers[0].textContent).toContain('left_file.txt')
    expect(headers[1].textContent).toContain('right_file.txt')
    expect(headers[1].textContent).toContain('Windows-1252')
    expect(target.querySelector('.compare-status-bar')?.textContent.trim()).toBe('3 changes · +3 · −1')
    await unmount(instance)
  })

  it('says the files are identical, and dims the change buttons, when nothing differs', async () => {
    const { target, instance } = await mountPane(
      layout({ identical: true, changes: 0, addedLines: 0, removedLines: 0 }),
    )

    expect(target.querySelector('.compare-status-bar')?.textContent.trim()).toBe('The files are identical')
    const buttons = [...target.querySelectorAll<HTMLButtonElement>('.compare-toolbar button')]
    expect(buttons.filter((button) => button.disabled)).toHaveLength(2)
    await unmount(instance)
  })

  it('renders only the rows near the viewport of a long file', async () => {
    const { target, instance } = await mountPane()

    const drawn = target.querySelectorAll('.row').length
    expect(drawn).toBeGreaterThan(5)
    expect(drawn).toBeLessThan(40)
    await unmount(instance)
  })

  it('re-lays out through compareSetView when a switch flips, then refetches the rows', async () => {
    mocks.setView.mockResolvedValue(layout({ changes: 1 }))
    const { target, instance } = await mountPane()
    const fetchesBefore = mocks.getRows.mock.calls.length

    switchInput(target, 'Ignore whitespace')?.click()

    await vi.waitFor(() => {
      expect(mocks.setView).toHaveBeenCalledWith('session_1', { ...DEFAULT_COMPARE_VIEW, ignoreWhitespace: true })
    })
    await vi.waitFor(() => {
      expect(mocks.getRows.mock.calls.length).toBeGreaterThan(fetchesBefore)
      expect(target.querySelector('.compare-status-bar')?.textContent).toContain('1 change ')
    })
    await unmount(instance)
  })

  it('sends the other two switches by their own field', async () => {
    mocks.setView.mockResolvedValue(layout())
    const { target, instance } = await mountPane()

    switchInput(target, 'Ignore line endings')?.click()
    await vi.waitFor(() => {
      expect(mocks.setView).toHaveBeenLastCalledWith('session_1', { ...DEFAULT_COMPARE_VIEW, ignoreLineEndings: true })
    })
    switchInput(target, 'Show all lines')?.click()
    await vi.waitFor(() => {
      expect(mocks.setView).toHaveBeenLastCalledWith('session_1', {
        ...DEFAULT_COMPARE_VIEW,
        ignoreLineEndings: true,
        showAll: true,
      })
    })
    await unmount(instance)
  })

  it('expands a fold by adding its id to expandedFolds', async () => {
    mocks.setView.mockResolvedValue(layout())
    const { target, instance } = await mountPane()

    target.querySelector<HTMLButtonElement>('.row.fold button')?.click()

    await vi.waitFor(() => {
      expect(mocks.setView).toHaveBeenCalledWith('session_1', { ...DEFAULT_COMPARE_VIEW, expandedFolds: [9] })
    })
    await unmount(instance)
  })

  it('forgets expanded folds when an ignore switch re-diffs, but keeps them for "Show all lines"', async () => {
    mocks.setView.mockResolvedValue(layout())
    const { target, instance } = await mountPane()

    target.querySelector<HTMLButtonElement>('.row.fold button')?.click()
    await vi.waitFor(() => {
      expect(mocks.setView).toHaveBeenLastCalledWith('session_1', { ...DEFAULT_COMPARE_VIEW, expandedFolds: [9] })
    })
    switchInput(target, 'Show all lines')?.click()
    await vi.waitFor(() => {
      expect(mocks.setView).toHaveBeenLastCalledWith('session_1', {
        ...DEFAULT_COMPARE_VIEW,
        showAll: true,
        expandedFolds: [9],
      })
    })
    switchInput(target, 'Ignore whitespace')?.click()
    await vi.waitFor(() => {
      expect(mocks.setView).toHaveBeenLastCalledWith('session_1', {
        ...DEFAULT_COMPARE_VIEW,
        showAll: true,
        ignoreWhitespace: true,
      })
    })
    await unmount(instance)
  })

  it('drops the answer of a toggle that a newer toggle has overtaken', async () => {
    let releaseFirst: (value: CompareLayout) => void = () => undefined
    mocks.setView
      .mockImplementationOnce(
        () =>
          new Promise<CompareLayout>((resolve) => {
            releaseFirst = resolve
          }),
      )
      .mockResolvedValueOnce(layout({ changes: 2 }))
    const { target, instance } = await mountPane()

    switchInput(target, 'Ignore whitespace')?.click()
    switchInput(target, 'Show all lines')?.click()
    await vi.waitFor(() => {
      expect(target.querySelector('.compare-status-bar')?.textContent).toContain('2 changes')
    })
    releaseFirst(layout({ changes: 7 }))
    await tick()

    expect(target.querySelector('.compare-status-bar')?.textContent).toContain('2 changes')
    await unmount(instance)
  })

  it('keeps the switches on the shown layout when the newest change fails', async () => {
    let rejectFirst: (error: unknown) => void = () => undefined
    mocks.setView
      .mockImplementationOnce(
        () =>
          new Promise<CompareLayout>((_resolve, reject) => {
            rejectFirst = reject
          }),
      )
      .mockRejectedValueOnce({ kind: 'timedOut' })
    const { target, instance } = await mountPane()

    switchInput(target, 'Ignore whitespace')?.click()
    switchInput(target, 'Show all lines')?.click()
    rejectFirst({ kind: 'cancelled' })

    // Neither change was ever laid out, so neither switch may claim it was.
    await vi.waitFor(() => {
      expect(switchInput(target, 'Show all lines')?.checked).toBe(false)
      expect(switchInput(target, 'Ignore whitespace')?.checked).toBe(false)
    })
    expect(target.querySelector('.compare-status-bar')?.textContent).toContain('3 changes')
    await unmount(instance)
  })

  it('shows an older answer that landed before the newer change failed, which is what the session holds', async () => {
    let releaseFirst: (value: CompareLayout) => void = () => undefined
    let rejectSecond: (error: unknown) => void = () => undefined
    mocks.setView
      .mockImplementationOnce(
        () =>
          new Promise<CompareLayout>((resolve) => {
            releaseFirst = resolve
          }),
      )
      .mockImplementationOnce(
        () =>
          new Promise<CompareLayout>((_resolve, reject) => {
            rejectSecond = reject
          }),
      )
    const { target, instance } = await mountPane()

    switchInput(target, 'Ignore whitespace')?.click()
    switchInput(target, 'Show all lines')?.click()
    releaseFirst(layout({ changes: 5 }))
    await vi.waitFor(() => {
      expect(target.querySelector('.compare-status-bar')?.textContent).toContain('5 changes')
    })
    rejectSecond({ kind: 'timedOut' })

    await vi.waitFor(() => {
      expect(switchInput(target, 'Show all lines')?.checked).toBe(false)
    })
    expect(switchInput(target, 'Ignore whitespace')?.checked).toBe(true)
    expect(target.querySelector('.compare-status-bar')?.textContent).toContain('5 changes')
    await unmount(instance)
  })

  it('takes rapid change presses one at a time, so the count never drifts', async () => {
    let releaseFirst: (row: number) => void = () => undefined
    mocks.findChange
      .mockImplementationOnce(
        () =>
          new Promise<number>((resolve) => {
            releaseFirst = resolve
          }),
      )
      .mockResolvedValueOnce(200)
    const { target, instance } = await mountPane()
    const pane = target.querySelector('.compare-text-pane')
    const press = () =>
      pane?.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'ArrowDown', altKey: true, bubbles: true, cancelable: true }),
      )

    press()
    press()
    press()
    await vi.waitFor(() => {
      expect(mocks.findChange).toHaveBeenCalledTimes(1)
    })
    releaseFirst(120)

    await vi.waitFor(() => {
      expect(target.querySelector('.position')?.textContent).toBe('Change 2 of 3')
    })
    // The presses made while one was in flight collapse into one queued step, taken from where the first landed.
    expect(mocks.findChange).toHaveBeenCalledTimes(2)
    expect(mocks.findChange).toHaveBeenLastCalledWith('session_1', 120, true)
    await unmount(instance)
  })

  it('lands on a change sitting exactly at the top row after a hand scroll', async () => {
    mocks.findChange.mockResolvedValueOnce(120)
    const { target, instance } = await mountPane()
    const ruler = target.querySelector<HTMLElement>('[data-compare-ruler]')
    vi.spyOn(ruler as HTMLElement, 'getBoundingClientRect').mockReturnValue({
      top: 0,
      height: 400,
      bottom: 400,
      left: 0,
      right: 12,
      width: 12,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    })
    // Row 128 centered puts row 120 at the top of a 16-row viewport.
    ruler?.dispatchEvent(new MouseEvent('click', { clientY: 128, bubbles: true }))
    await tick()

    target
      .querySelector('.compare-text-pane')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', altKey: true, bubbles: true, cancelable: true }))

    await vi.waitFor(() => {
      expect(mocks.findChange).toHaveBeenCalledWith('session_1', 119, true)
    })
    await unmount(instance)
  })

  it('walks to the next change on the key, announces it, and shows which one it is', async () => {
    mocks.findChange.mockResolvedValueOnce(120)
    const { target, instance } = await mountPane()

    target
      .querySelector('.compare-text-pane')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', altKey: true, bubbles: true, cancelable: true }))

    await vi.waitFor(() => {
      expect(target.querySelector('[data-live-announcer]')?.textContent).toBe('Change 1 of 3, lines 121–123')
    })
    expect(mocks.findChange).toHaveBeenCalledWith('session_1', 0, true)
    expect(target.querySelector('.position')?.textContent).toBe('Change 1 of 3')
    await unmount(instance)
  })

  it('walks with the toolbar buttons too, and says when there is no further change', async () => {
    mocks.findChange.mockResolvedValueOnce(null)
    const { target, instance } = await mountPane()

    const next = [...target.querySelectorAll<HTMLButtonElement>('.compare-toolbar button')].find((button) =>
      button.textContent.includes('Next change'),
    )
    next?.click()

    await vi.waitFor(() => {
      expect(target.querySelector('[data-live-announcer]')?.textContent).toBe('No more changes')
    })
    await unmount(instance)
  })

  it('jumps to the clicked fraction of the file from the overview ruler', async () => {
    const { target, instance } = await mountPane()
    const ruler = target.querySelector<HTMLElement>('[data-compare-ruler]')
    vi.spyOn(ruler as HTMLElement, 'getBoundingClientRect').mockReturnValue({
      top: 100,
      height: 200,
      bottom: 300,
      left: 0,
      right: 12,
      width: 12,
      x: 0,
      y: 100,
      toJSON: () => ({}),
    })

    ruler?.dispatchEvent(new MouseEvent('click', { clientY: 200, bubbles: true }))

    // Half way down a 400-row file: the first fetched block now covers the middle.
    await vi.waitFor(() => {
      expect(mocks.getRows.mock.calls.some((call) => (call[1] as number) >= 100 && (call[1] as number) <= 200)).toBe(
        true,
      )
    })
    await unmount(instance)
  })
})
