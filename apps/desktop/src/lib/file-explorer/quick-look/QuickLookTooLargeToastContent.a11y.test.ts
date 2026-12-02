/**
 * Tier 3 a11y + behavior tests for `QuickLookTooLargeToastContent.svelte`: the toast for a
 * file inside an archive over the Quick Look size limit. Two buttons: "Edit the limit"
 * (deep-links to the limit's row in Settings > Advanced) and "Dismiss".
 */

import { describe, it, vi, expect, beforeEach } from 'vitest'
import { mount, tick } from 'svelte'

import QuickLookTooLargeToastContent from './QuickLookTooLargeToastContent.svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'
import { dismissToast } from '#lib/ui/toast/index.js'
import { openSettingsWindow } from '#lib/settings/settings-window.js'

vi.mock('#lib/ui/toast/index.js', () => ({ dismissToast: vi.fn() }))
vi.mock('#lib/settings/settings-window.js', () => ({
  openSettingsWindow: vi.fn(() => Promise.resolve()),
  settingAnchorId: (id: string) => `setting-${id}`,
}))

function render(): HTMLElement {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mount(QuickLookTooLargeToastContent, {
    target,
    props: { toastId: 'quick-look-too-large', sizeText: '120 MB', limitText: '50 MB' },
  })
  return target
}

function button(target: HTMLElement, label: string): HTMLButtonElement {
  const found = Array.from(target.querySelectorAll('button')).find((b) => b.textContent.trim() === label)
  if (!found) throw new Error(`${label} button missing`)
  return found
}

describe('QuickLookTooLargeToastContent', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('default render has no a11y violations', async () => {
    const target = render()
    await tick()
    await expectNoA11yViolations(target)
  })

  it('names the file’s size and the limit', () => {
    const text = render().textContent
    expect(text).toContain('This file is too big (120 MB) to use Quick Look on (current limit: 50 MB).')
    expect(text).toContain('raise the 50 MB limit in Settings')
  })

  it('Edit the limit closes the toast and opens the limit’s row in Settings > Advanced', async () => {
    const target = render()
    await tick()
    button(target, 'Edit the limit').click()
    expect(dismissToast).toHaveBeenCalledWith('quick-look-too-large')
    expect(openSettingsWindow).toHaveBeenCalledWith(
      'quick-look-limit-toast',
      ['Advanced'],
      'setting-advanced.quickLookSizeLimitMb',
    )
  })

  it('Dismiss closes the toast only', async () => {
    const target = render()
    await tick()
    button(target, 'Dismiss').click()
    expect(dismissToast).toHaveBeenCalledWith('quick-look-too-large')
    expect(openSettingsWindow).not.toHaveBeenCalled()
  })
})
