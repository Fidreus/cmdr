/**
 * Tier 3 a11y tests for the shared `PresetsControl` over the dialog's presets (`presets-host.ts`):
 * the Presets button with a preset loaded, its menu open on the numbered saved presets, and the name popover asking before it
 * replaces a taken name.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { mount, tick, unmount } from 'svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'
import PresetsControl from '#lib/presets/PresetsControl.svelte'
import { syncPresetsHost } from './presets-host'
import { createSyncState, type SyncState } from './sync-state.svelte'
import { REQUEST, primeIpc } from './sync-a11y-fixtures'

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

async function mountControl(): Promise<{ root: HTMLElement; tool: SyncState; control: { openSave: () => void } }> {
  const tool = createSyncState({ request: REQUEST, includeHiddenDefault: false, progressIntervalMs: () => 200 })
  await tool.open()
  await tool.loadPresets()
  const root = document.createElement('div')
  document.body.appendChild(root)
  const control = mount(PresetsControl, { target: root, props: { host: syncPresetsHost(tool) } })
  cleanup = () => {
    void unmount(control)
    tool.dispose()
  }
  await settle()
  return { root, tool, control }
}

describe('Synchronize folders presets a11y', () => {
  it('the button has no violations', async () => {
    const { root } = await mountControl()
    await expectNoA11yViolations(root)
  })

  it('the open menu, numbered rows showing, has no violations', async () => {
    const { root } = await mountControl()
    root.querySelector('button')?.click()
    await settle()
    expect(document.querySelector('[data-menu]')).not.toBeNull()
    expect(document.body.textContent).toContain('Documents to NAS')
    await expectNoA11yViolations(document.body)
  })

  it('the name popover, asking before it replaces a taken name, has no violations', async () => {
    const { control } = await mountControl()
    control.openSave()
    await settle()
    const name = document.querySelector<HTMLInputElement>('.ui-popover input')
    if (!name) throw new Error('the name popover did not open')
    name.value = 'photos'
    name.dispatchEvent(new Event('input', { bubbles: true }))
    await settle()
    name.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))
    await settle()
    expect(document.querySelector('.ui-popover [role="alert"]')).not.toBeNull()
    await expectNoA11yViolations(document.body)
  })
})
