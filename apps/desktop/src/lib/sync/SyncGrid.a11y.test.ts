/**
 * Tier 3 a11y tests for `SyncGrid.svelte`: the treegrid with an open folder that holds items
 * the list doesn't show, a copy, a delete, a type conflict, and a row the person changed.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { mount, tick, unmount } from 'svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'
import SyncGrid from './SyncGrid.svelte'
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
      'getSyncProfiles',
      'saveSyncProfile',
      'deleteSyncProfile',
      'renameSyncProfile',
      'moveSyncProfile',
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
    const component = mount(SyncGrid, { target, props: { tool, onIntent: vi.fn() } })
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
    await expectNoA11yViolations(target)
  })
})
