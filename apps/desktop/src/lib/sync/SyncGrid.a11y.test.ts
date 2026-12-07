/**
 * Tier 3 a11y tests for `SyncGrid.svelte`: the treegrid with an open folder that holds items
 * the list doesn't show, a copy, a delete, a type conflict, and a row the person changed.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { mount, tick, unmount } from 'svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'
import SyncGrid from './SyncGrid.svelte'
import SyncStatusSlot from './SyncStatusSlot.svelte'
import { createSyncState } from './sync-state.svelte'
import { REQUEST, ROWS, primeIpc } from './sync-a11y-fixtures'

const { ipc } = vi.hoisted(() => ({
  ipc: Object.fromEntries(
    [
      'syncOpen',
      'syncWaitReady',
      'syncCancel',
      'syncClose',
      'syncGetRows',
      'syncSetExpanded',
      'syncSetFilters',
      'syncSetAction',
      'syncResetAction',
      'syncSetOptions',
      'syncCompareContents',
      'syncSummary',
      'syncStart',
      'onSyncWalkProgress',
      'onSyncContentProgress',
      'getSyncPresets',
      'saveSyncPreset',
      'deleteSyncPreset',
      'renameSyncPreset',
      'moveSyncPreset',
      'getSyncLastSettings',
      'saveSyncLastSettings',
    ].map((name) => [name, vi.fn()]),
  ),
}))
vi.mock('#lib/tauri-commands/sync.js', () => ipc)

async function settle(): Promise<void> {
  for (let i = 0; i < 4; i++) {
    await tick()
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
}

let cleanup: (() => void) | undefined
beforeEach(() => {
  vi.clearAllMocks()
  primeIpc(ipc)
})
afterEach(() => {
  cleanup?.()
  cleanup = undefined
  document.body.innerHTML = ''
})

describe('SyncGrid a11y', () => {
  it('a treegrid of every kind of row has no violations', async () => {
    const tool = createSyncState({ request: REQUEST, includeHiddenDefault: false, progressIntervalMs: () => 200 })
    await tool.open()
    const target = document.createElement('div')
    document.body.appendChild(target)
    const component = mount(SyncGrid, { target, props: { tool, onIntent: vi.fn(), onRefusal: vi.fn() } })
    cleanup = () => {
      void unmount(component)
      tool.dispose()
    }
    await settle()
    const grid = target.querySelector('[role="treegrid"]')
    expect(grid).not.toBeNull()
    expect(target.querySelectorAll('[role="row"][aria-level]').length).toBe(ROWS.length)
    // The conflict and the unlisted items are said in words, never by color alone.
    expect(grid?.textContent).toContain('holds items the list doesn’t show')
    // Why the conflict is undecided, in the row's words too.
    expect(grid?.textContent).toContain('One side is a file and the other a folder, so Cmdr can’t tell which to keep')
    // Each arrow with something to pick is a button that names it.
    const arrows = [...target.querySelectorAll<HTMLButtonElement>('button.action')]
    expect(arrows.map((b) => b.getAttribute('aria-label'))).toEqual([
      'Change the action, now: Copy to the right',
      'Change the action, now: Delete on the right',
      'Change the action, now: Not decided',
      'Change the action, now: Skip',
    ])
    expect(arrows.every((b) => b.tabIndex === -1)).toBe(true)
    await expectNoA11yViolations(target)
  })

  it('an undecided arrow’s tooltip says why and what a click does', async () => {
    const tool = createSyncState({ request: REQUEST, includeHiddenDefault: false, progressIntervalMs: () => 200 })
    await tool.open()
    const target = document.createElement('div')
    document.body.appendChild(target)
    const component = mount(SyncGrid, { target, props: { tool, onIntent: vi.fn(), onRefusal: vi.fn() } })
    cleanup = () => {
      void unmount(component)
      tool.dispose()
    }
    await settle()
    vi.useFakeTimers()
    const undecided = [...target.querySelectorAll<HTMLButtonElement>('button.action')][2]
    undecided.dispatchEvent(new MouseEvent('mouseenter', { bubbles: true }))
    vi.advanceTimersByTime(500)
    const tip = document.body.querySelector('[role="tooltip"]')
    expect(tip?.textContent).toContain(
      'Not decided\nOne side is a file and the other a folder, so Cmdr can’t tell which to keep\nClick to choose a direction',
    )
    vi.useRealTimers()
  })

  it('a click on an arrow asks for the row’s next choice from that row', async () => {
    const tool = createSyncState({ request: REQUEST, includeHiddenDefault: false, progressIntervalMs: () => 200 })
    await tool.open()
    const target = document.createElement('div')
    document.body.appendChild(target)
    const onIntent = vi.fn()
    const component = mount(SyncGrid, { target, props: { tool, onIntent, onRefusal: vi.fn() } })
    cleanup = () => {
      void unmount(component)
      tool.dispose()
    }
    await settle()
    const arrows = [...target.querySelectorAll<HTMLButtonElement>('button.action')]
    arrows[1].click()
    expect(onIntent).toHaveBeenLastCalledWith({ kind: 'row', action: 'cycle' })
    expect(tool.grid.cursorIndex).toBe(2)

    // On a selected row, the selection stays and the clicked row leads.
    tool.grid.setCursor(1)
    tool.grid.extend(1)
    await settle()
    arrows[0].click()
    expect(onIntent).toHaveBeenLastCalledWith({ kind: 'row', action: 'cycle', lead: 1 })
    expect(tool.grid.targetIndexes()).toEqual([1, 2])
  })
})

/** The Show row's status slot: what a ready comparison found, in the slot that never moves Refresh. */
describe('SyncStatusSlot a11y', () => {
  it('a ready comparison’s status has no violations', async () => {
    const tool = createSyncState({ request: REQUEST, includeHiddenDefault: false, progressIntervalMs: () => 200 })
    await tool.open()
    const target = document.createElement('div')
    document.body.appendChild(target)
    const component = mount(SyncStatusSlot, { target, props: { tool } })
    cleanup = () => {
      void unmount(component)
      tool.dispose()
    }
    await settle()
    expect(target.querySelector('[role="status"]')).not.toBeNull()
    await expectNoA11yViolations(target)
  })
})
