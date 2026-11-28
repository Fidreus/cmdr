/**
 * Tier 3 a11y tests for the compare window's text view: the whole pane (toolbar, rows of every
 * kind, a fold, the status bar, the ruler), the toolbar on its own, and the identical-files state.
 * One file for the directory (`svelte-tests` charges per test FILE, `docs/testing.md`).
 */
import { afterEach, beforeEach, describe, it, vi } from 'vitest'
import { mount, unmount } from 'svelte'

const mocks = vi.hoisted(() => ({ getRows: vi.fn() }))

vi.mock('#lib/tauri-commands/index.js', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  compareGetRows: mocks.getRows,
}))

import CompareTextPane from './CompareTextPane.svelte'
import CompareToolbar from './CompareToolbar.svelte'
import { DEFAULT_COMPARE_VIEW } from '#lib/tauri-commands/index.js'
import { expectNoA11yViolations } from '#lib/test-a11y.js'
import { cell, equalRow, layoutOf, openResultOf, row } from './compare-test-fixtures'

const rows = [
  equalRow('unchanged', 0),
  row('removed', cell('only on the left', 1), null),
  row('added', null, cell('only on the right', 1)),
  row(
    'changed',
    cell('before', 2, { inline: [{ start: 0, len: 6 }] }),
    cell('after', 2, { inline: [{ start: 0, len: 5 }] }),
  ),
  row('changed', cell('same', 3, { eol: 'crLf' }), cell('same', 3, { eol: 'lf' })),
  row('fold', null, null, { foldId: 1, hiddenLines: 30 }),
  row('equal', cell('long', 4, { continues: true }), cell('long', 4, { continues: true })),
]

let heightSpy: { mockRestore: () => void }

beforeEach(() => {
  mocks.getRows.mockReset()
  mocks.getRows.mockResolvedValue({ firstRow: 0, rows })
  heightSpy = vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(314)
})

afterEach(() => {
  heightSpy.mockRestore()
  document.body.innerHTML = ''
})

describe('compare text view accessibility', () => {
  it('the pane has no violations with every kind of row on screen', async () => {
    const target = document.createElement('div')
    document.body.appendChild(target)
    const instance = mount(CompareTextPane, {
      target,
      props: { result: openResultOf(layoutOf({ totalRows: rows.length })) },
    })
    await vi.waitFor(() => {
      if (target.querySelector('.row.fold') === null) throw new Error('rows have not arrived')
    })

    await expectNoA11yViolations(target)
    await unmount(instance)
  })

  it('the pane has no violations when the files are identical', async () => {
    mocks.getRows.mockResolvedValue({ firstRow: 0, rows: [equalRow('same', 0)] })
    const target = document.createElement('div')
    document.body.appendChild(target)
    const identical = layoutOf({
      totalRows: 1,
      identical: true,
      changes: 0,
      addedLines: 0,
      removedLines: 0,
      ruler: [null],
    })
    const instance = mount(CompareTextPane, { target, props: { result: openResultOf(identical) } })
    await vi.waitFor(() => {
      if (target.querySelector('.row:not(.placeholder)') === null) throw new Error('rows have not arrived')
    })

    await expectNoA11yViolations(target)
    await unmount(instance)
  })

  it('the toolbar has no violations', async () => {
    const target = document.createElement('div')
    document.body.appendChild(target)
    const result = openResultOf()
    const instance = mount(CompareToolbar, {
      target,
      props: {
        left: result.left,
        right: result.right,
        view: { ...DEFAULT_COMPARE_VIEW, showAll: true },
        hasChanges: true,
        onToggle: () => undefined,
        onPrevChange: () => undefined,
        onNextChange: () => undefined,
      },
    })

    await expectNoA11yViolations(target)
    await unmount(instance)
  })
})
