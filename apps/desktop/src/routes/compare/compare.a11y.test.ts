/**
 * Tier 3 a11y tests for the compare window's text view: both layouts with every kind of row on
 * screen (equal, inserted, deleted, modified with inline marks, an ending-only difference, a
 * continuation row, a fold), with and without Differentiate without color, the identical-files
 * state, and the toolbar with its chips, and folded with its menu open. One file for the directory (`svelte-tests` charges
 * per test FILE, `docs/testing.md`).
 */
import { afterEach, beforeEach, describe, it, vi } from 'vitest'
import { mount, tick, unmount } from 'svelte'

const mocks = vi.hoisted(() => ({ getLines: vi.fn(), getSegments: vi.fn(), aligned: false }))

vi.mock('#lib/tauri-commands/index.js', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  compareGetLines: mocks.getLines,
  compareGetSegments: mocks.getSegments,
}))

vi.mock('./compare-prefs', () => ({ writeCompareOption: () => undefined }))

import CompareTextPane from './CompareTextPane.svelte'
import CompareToolbar from './CompareToolbar.svelte'
import { type CompareAxis, type CompareSide } from '#lib/tauri-commands/index.js'
import { expectNoA11yViolations } from '#lib/test-a11y.js'
import { answerLines, answerSegments, fakeDiff, openResultOf, type FakeDiff } from './compare-test-fixtures'

function everyKind(): FakeDiff {
  const diff = fakeDiff([
    { kind: 'equal', left: 2, right: 2 },
    { kind: 'deleted', left: 1, right: 0 },
    { kind: 'inserted', left: 0, right: 1 },
    { kind: 'modified', left: 2, right: 1 },
    { kind: 'fold', left: 1, right: 1, hidden: 30 },
    { kind: 'equal', left: 2, right: 2 },
  ])
  // An ending-only difference (empty inline) and a long line's continuation.
  diff.lines.left[4] = { ...diff.lines.left[4], inline: [], eol: 'crLf' }
  diff.lines.left[6] = { ...diff.lines.left[6], continues: true }
  return diff
}

function serve(diff: FakeDiff): void {
  mocks.getLines.mockImplementation((_s: string, side: CompareSide, from: number, count: number) =>
    answerLines(diff, side, from, count),
  )
  mocks.getSegments.mockImplementation((_s: string, axis: CompareAxis, from: number, to: number) =>
    answerSegments(diff, axis, from, to),
  )
}

let heightSpy: { mockRestore: () => void }

beforeEach(() => {
  mocks.getLines.mockReset()
  mocks.getSegments.mockReset()
  mocks.aligned = false
  heightSpy = vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(318)
})

afterEach(() => {
  heightSpy.mockRestore()
  document.documentElement.classList.remove('differentiate-without-color')
  document.body.innerHTML = ''
})

async function mountPane(diff: FakeDiff) {
  serve(diff)
  const target = document.createElement('div')
  document.body.appendChild(target)
  const instance = mount(CompareTextPane, {
    target,
    props: {
      result: openResultOf(diff.layout),
      opened: { ignoreWhitespace: false, ignoreLineEndings: false, showAll: false, alignChanges: mocks.aligned },
    },
  })
  await vi.waitFor(() => {
    if (
      target.querySelector('.cell.fold') === null &&
      target.querySelector('.cell[data-kind="equal"] .text') === null
    ) {
      throw new Error('rows have not arrived')
    }
  })
  await tick()
  return { target, instance }
}

describe('compare text view accessibility', () => {
  it('the connected layout has no violations with every kind of row on screen', async () => {
    const { target, instance } = await mountPane(everyKind())

    await expectNoA11yViolations(target)
    await unmount(instance)
  })

  it('the aligned layout has no violations, fillers included', async () => {
    mocks.aligned = true
    const { target, instance } = await mountPane(everyKind())
    await vi.waitFor(() => {
      if (target.querySelector('.filler') === null) throw new Error('fillers have not arrived')
    })

    await expectNoA11yViolations(target)
    await unmount(instance)
  })

  it('has no violations with the shape marks of Differentiate without color', async () => {
    document.documentElement.classList.add('differentiate-without-color')
    const { target, instance } = await mountPane(everyKind())

    await expectNoA11yViolations(target)
    await unmount(instance)
  })

  it('has no violations when the files are identical', async () => {
    const { target, instance } = await mountPane(fakeDiff([{ kind: 'equal', left: 3, right: 3 }]))

    await expectNoA11yViolations(target)
    await unmount(instance)
  })

  function mountToolbar() {
    const target = document.createElement('div')
    document.body.appendChild(target)
    const instance = mount(CompareToolbar, {
      target,
      props: {
        options: { ignoreWhitespace: false, ignoreLineEndings: true, showAll: true, alignChanges: false },
        changes: 7,
        currentChange: 2,
        onToggle: () => undefined,
        onPrevChange: () => undefined,
        onNextChange: () => undefined,
      },
    })
    return { target, instance }
  }

  it('the toolbar has no violations with its option chips', async () => {
    const { target, instance } = mountToolbar()
    await tick()

    await expectNoA11yViolations(target)
    await unmount(instance)
  })

  it('the toolbar has no violations folded, with its view options open', async () => {
    // Too narrow for the chips: the row is 400 px wide and the room beside the count 100.
    const widthSpy = vi.spyOn(HTMLElement.prototype, 'offsetWidth', 'get').mockImplementation(function (
      this: HTMLElement,
    ) {
      return this.hasAttribute('data-compare-chips') ? 400 : 50
    })
    const { target, instance } = mountToolbar()
    await vi.waitFor(() => {
      if (target.querySelector('button[aria-haspopup="menu"]') === null) throw new Error('not folded')
    })
    target.querySelector<HTMLButtonElement>('button[aria-haspopup="menu"]')?.click()
    await vi.waitFor(() => {
      if (document.querySelector('[data-menu-row="showAll"]') === null) throw new Error('menu not open')
    })

    await expectNoA11yViolations(document.body)
    widthSpy.mockRestore()
    await unmount(instance)
  })
})
