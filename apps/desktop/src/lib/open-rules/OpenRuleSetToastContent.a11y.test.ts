import { describe, it, expect, vi } from 'vitest'
import { mount, tick } from 'svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'

const m = vi.hoisted(() => ({
  openSettingsToOpenRules: vi.fn(() => Promise.resolve()),
  dismissToast: vi.fn(),
}))
vi.mock('./open-rules-settings-link', () => ({ openSettingsToOpenRules: m.openSettingsToOpenRules }))
vi.mock('#lib/ui/toast/index.js', () => ({ dismissToast: m.dismissToast }))

import OpenRuleSetToastContent from './OpenRuleSetToastContent.svelte'

async function mountToast(): Promise<HTMLElement> {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mount(OpenRuleSetToastContent, {
    target,
    props: { toastId: 'open-rule-set-by-menu', message: 'From now on, Cmdr opens .flac files with foobar2000.' },
  })
  await tick()
  return target
}

describe('the "Always open with" toast body', () => {
  it('has no a11y violations', async () => {
    await expectNoA11yViolations(await mountToast())
  })

  it('“Settings” closes the toast and opens Settings at the rules', async () => {
    const target = await mountToast()
    Array.from(target.querySelectorAll('button'))
      .find((b) => b.textContent.trim() === 'Settings')
      ?.click()
    await tick()

    expect(m.dismissToast).toHaveBeenCalledWith('open-rule-set-by-menu')
    expect(m.openSettingsToOpenRules).toHaveBeenCalledWith('open-rules-menu-toast')
  })
})
