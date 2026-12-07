/**
 * The shared Presets control's behavior over a plain test host: the button's "(edited)", the menu
 * calling the host, the host's own rows, the replace ask, a full list keeping the popover open,
 * and F2's two roads toggling the menu once.
 */
import { afterEach, describe, expect, it, vi } from 'vitest'
import { mount, tick, unmount } from 'svelte'
import PresetsControl from './PresetsControl.svelte'
import type { KeyRoad } from './preset-keys'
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

interface Control {
  openSave: () => void
  pressOpenKey: (road: KeyRoad) => void
}

async function mountControl(host: PresetsHost<PresetLike>): Promise<{ root: HTMLElement; control: Control }> {
  const root = document.createElement('div')
  document.body.appendChild(root)
  const control = mount(PresetsControl, { target: root, props: { host } }) as unknown as Control
  cleanup = () => {
    void unmount(control)
  }
  await settle()
  return { root, control }
}

function menuRow(value: string): HTMLElement {
  const row = document.querySelector<HTMLElement>(`[data-menu] [data-menu-row="${value}"]`)
  if (!row) throw new Error(`no menu row ${value}`)
  return row
}

function key(k: string): void {
  ;(document.activeElement ?? document.body).dispatchEvent(
    new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }),
  )
}

async function submitName(value: string): Promise<void> {
  const field = document.querySelector<HTMLInputElement>('.ui-popover input')
  if (!field) throw new Error('the name popover did not open')
  field.value = value
  field.dispatchEvent(new Event('input', { bubbles: true }))
  await settle()
  field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))
  await settle()
}

describe('PresetsControl', () => {
  it('names the loaded preset on the button, with "(edited)" once the settings differ', async () => {
    const { root } = await mountControl(testHost({ edited: false }))
    expect(root.querySelector('.loaded-name')?.textContent.trim()).toBe('Photos')
    cleanup?.()
    const edited = await mountControl(testHost({ edited: true }))
    expect(edited.root.querySelector('.loaded-name')?.textContent.trim()).toBe('Photos (edited)')
  })

  it('loads a preset and runs a host row from the menu', async () => {
    const run = vi.fn()
    const host = testHost({ extraRows: [{ id: 'reset', label: 'multiRename.presets.reset', run }] })
    const { root } = await mountControl(host)
    root.querySelector('button')?.click()
    await settle()
    menuRow('saved:p1').click()
    await settle()
    expect(host.load).toHaveBeenCalledWith('p1')
    root.querySelector('button')?.click()
    await settle()
    menuRow('reset').click()
    await settle()
    expect(run).toHaveBeenCalledOnce()
  })

  it('asks before saving over a taken name, and a second Enter replaces it', async () => {
    const host = testHost()
    const { control } = await mountControl(host)
    control.openSave()
    await settle()
    await submitName('photos')
    expect(host.save).not.toHaveBeenCalled()
    expect(document.querySelector('.ui-popover [role="alert"]')?.textContent).toContain('Photos')
    const field = document.querySelector<HTMLInputElement>('.ui-popover input')
    field?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))
    await settle()
    expect(host.save).toHaveBeenCalledWith('photos')
  })

  it('keeps the popover open on a full list and says how many presets Cmdr keeps', async () => {
    const host = testHost({ save: vi.fn(() => Promise.resolve({ type: 'listFull' as const, max: 200 })) })
    const { control } = await mountControl(host)
    control.openSave()
    await settle()
    await submitName('Fresh')
    expect(document.querySelector('.ui-popover input')).not.toBeNull()
    expect(document.querySelector('.ui-popover [role="alert"]')?.textContent).toContain('200')
  })

  it('renames a preset through its submenu, its own name in any case replacing nothing', async () => {
    const host = testHost()
    const { root } = await mountControl(host)
    root.querySelector('button')?.click()
    await settle()
    // The first row is current: → opens its submenu on Rename…, and Enter picks it.
    key('ArrowRight')
    await settle()
    key('Enter')
    await settle()
    expect(document.querySelector<HTMLInputElement>('.ui-popover input')?.value).toBe('Documents to NAS')
    await submitName('DOCUMENTS TO NAS')
    expect(document.querySelector('.ui-popover [role="alert"]')).toBeNull()
    expect(host.rename).toHaveBeenCalledWith({ id: 'p1', name: 'DOCUMENTS TO NAS' })
  })

  it('toggles the menu once when one F2 arrives by both roads', async () => {
    const { control } = await mountControl(testHost())
    control.pressOpenKey('keyboard')
    control.pressOpenKey('menu')
    await settle()
    expect(document.querySelector('[data-menu]')).not.toBeNull()
  })
})
