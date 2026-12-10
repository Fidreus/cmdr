import { describe, it, expect, vi } from 'vitest'
import { mount, tick } from 'svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'

const m = vi.hoisted(() => ({
  openSettingsToOpenRules: vi.fn(() => Promise.resolve()),
  dismissToast: vi.fn(),
}))
vi.mock('./open-rules-settings-link', () => ({ openSettingsToOpenRules: m.openSettingsToOpenRules }))
vi.mock('#lib/ui/toast/index.js', () => ({ dismissToast: m.dismissToast }))

import RuleAppMissingToastContent from './RuleAppMissingToastContent.svelte'

async function mountToast(
  onOpenIgnoringRule: () => void,
  defaultAppName: string | null = 'Music',
): Promise<HTMLElement> {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mount(RuleAppMissingToastContent, {
    target,
    props: {
      toastId: 'opening-file',
      message:
        'Cmdr didn’t open song.flac. Your rules open .flac files with foobar2000, and that app isn’t on this Mac.',
      defaultAppName,
      onOpenIgnoringRule,
    },
  })
  await tick()
  return target
}

function button(target: HTMLElement, label: string): HTMLButtonElement | undefined {
  return Array.from(target.querySelectorAll('button')).find((b) => b.textContent.trim() === label)
}

describe('the rule-app-missing toast', () => {
  it('has no a11y violations', async () => {
    await expectNoA11yViolations(await mountToast(() => {}))
  })

  it('“Open in Music” names the OS’s app, closes the toast, and opens the file past the rules', async () => {
    const open = vi.fn()
    const target = await mountToast(open)
    button(target, 'Open in Music')?.click()

    expect(m.dismissToast).toHaveBeenCalledWith('opening-file')
    expect(open).toHaveBeenCalledOnce()
  })

  it('words the button without a name when the OS has no app for the type', async () => {
    const open = vi.fn()
    const target = await mountToast(open, null)
    button(target, 'Open without the rule')?.click()

    expect(open).toHaveBeenCalledOnce()
  })

  it('“Edit rules” closes the toast and opens Settings at the rules', async () => {
    const target = await mountToast(() => {})
    button(target, 'Edit rules')?.click()
    await tick()

    expect(m.dismissToast).toHaveBeenCalledWith('opening-file')
    expect(m.openSettingsToOpenRules).toHaveBeenCalledWith('open-rules-toast')
  })
})
