/**
 * Tier 3 a11y tests for the shared `PresetsControl.svelte` over a plain test host: the button with
 * an edited preset loaded, the menu with a host row and a submenu showing, and the name popover
 * asking before it replaces a taken name, then saying the list is full. Each host keeps a test of
 * its own wiring (`#lib/multi-rename/presets-host.a11y.test.ts`, `#lib/sync/presets-host.a11y.test.ts`).
 */
import { afterEach, describe, it } from 'vitest'
import { mount, tick, unmount } from 'svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'
import PresetsControl from './PresetsControl.svelte'
import type { PresetLike } from './preset-menu'
import type { PresetsHost } from './presets-host'
import { testHost } from './presets-test-host'

async function settle(): Promise<void> {
  for (let i = 0; i < 4; i++) {
    await tick()
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
}

let cleanup: (() => void) | undefined
afterEach(() => {
  cleanup?.()
  cleanup = undefined
  document.body.innerHTML = ''
})

async function mountControl(
  host: PresetsHost<PresetLike> = testHost(),
): Promise<{ root: HTMLElement; control: { openSave: () => void } }> {
  const root = document.createElement('div')
  document.body.appendChild(root)
  const control = mount(PresetsControl, { target: root, props: { host } })
  cleanup = () => {
    void unmount(control)
  }
  await settle()
  return { root, control }
}

function key(k: string): void {
  ;(document.activeElement ?? document.body).dispatchEvent(
    new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }),
  )
}

async function typeName(value: string): Promise<HTMLInputElement> {
  const name = document.querySelector<HTMLInputElement>('.ui-popover input')
  if (!name) throw new Error('the name popover did not open')
  name.value = value
  name.dispatchEvent(new Event('input', { bubbles: true }))
  await settle()
  name.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))
  await settle()
  return name
}

describe('PresetsControl a11y', () => {
  it('the button, with an edited preset loaded, has no violations', async () => {
    const { root } = await mountControl()
    await expectNoA11yViolations(root)
  })

  it('the open menu, a host row and a submenu showing, has no violations', async () => {
    const host = testHost({ extraRows: [{ id: 'reset', label: 'multiRename.presets.reset', run: () => {} }] })
    const { root } = await mountControl(host)
    root.querySelector('button')?.click()
    await settle()
    key('ArrowRight')
    await settle()
    if (document.querySelectorAll('[role="menu"]').length < 2) throw new Error('the submenu did not open')
    await expectNoA11yViolations(document.body)
  })

  it('the name popover, asking before it replaces a taken name, has no violations', async () => {
    const { control } = await mountControl()
    control.openSave()
    await settle()
    await typeName('photos')
    if (!document.querySelector('.ui-popover [role="alert"]')) throw new Error('no replace prompt')
    await expectNoA11yViolations(document.body)
  })

  it('the name popover, saying the list is full, has no violations', async () => {
    const { control } = await mountControl(testHost({ save: () => Promise.resolve({ type: 'listFull', max: 200 }) }))
    control.openSave()
    await settle()
    await typeName('Fresh')
    if (!document.querySelector('.ui-popover [role="alert"]')) throw new Error('no list-full note')
    await expectNoA11yViolations(document.body)
  })
})
