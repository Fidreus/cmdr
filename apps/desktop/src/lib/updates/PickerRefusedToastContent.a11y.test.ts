/**
 * Tier 3 a11y + behavior tests for `PickerRefusedToastContent.svelte`: the notice for a picker macOS refused after a
 * silent update replaced the bundle. Restart is the fix, so the button has to run it.
 */

import { describe, expect, it, vi } from 'vitest'
import { mount, tick } from 'svelte'
import PickerRefusedToastContent from './PickerRefusedToastContent.svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'

const { relaunchAppMock } = vi.hoisted(() => ({ relaunchAppMock: vi.fn(() => Promise.resolve()) }))

vi.mock('#lib/tauri-commands/index.js', () => ({ relaunchApp: relaunchAppMock }))

async function render(): Promise<HTMLElement> {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mount(PickerRefusedToastContent, { target, props: { toastId: 'picker-refused' } })
  await tick()
  return target
}

describe('PickerRefusedToastContent', () => {
  it('says a restart fixes it', async () => {
    const target = await render()
    expect(target.textContent).toContain('Cmdr was updated in the background. Restart it to use this.')
  })

  it('restarts the app from its Restart button', async () => {
    const target = await render()
    const restart = [...target.querySelectorAll('button')].find((el) => el.textContent.trim() === 'Restart now')
    expect(restart).toBeDefined()
    restart?.click()
    expect(relaunchAppMock).toHaveBeenCalledOnce()
  })

  it('has no a11y violations', async () => {
    await expectNoA11yViolations(await render())
  })
})
