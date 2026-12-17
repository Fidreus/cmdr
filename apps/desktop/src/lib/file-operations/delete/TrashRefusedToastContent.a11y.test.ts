/**
 * Tier 3 a11y + behavior tests for `TrashRefusedToastContent.svelte` and the
 * `AskFinderOffer.svelte` it renders: the warning after a cloud drive refused part
 * of a trash, with "Ask Finder to delete" and "Always do this" (cmdr-reports#164).
 */

import { describe, it, vi, expect, beforeEach } from 'vitest'
import { mount, tick } from 'svelte'

import TrashRefusedToastContent from './TrashRefusedToastContent.svelte'
import AskFinderOffer from './AskFinderOffer.svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'
import { dismissToast } from '#lib/ui/toast/index.js'
import { setSetting } from '#lib/settings/index.js'

vi.mock('#lib/ui/toast/index.js', () => ({
  dismissToast: vi.fn(),
}))
vi.mock(import('#lib/settings/index.js'), async (importOriginal) => ({
  ...(await importOriginal()),
  setSetting: vi.fn(),
}))

const message = 'Your cloud drive wouldn’t let Cmdr move 1 item to the trash.'

function mountToast(onAsk: () => void): HTMLElement {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mount(TrashRefusedToastContent, { target, props: { toastId: 'trash-refused', message, onAsk } })
  return target
}

function askButton(target: HTMLElement): HTMLButtonElement {
  const button = Array.from(target.querySelectorAll('button')).find(
    (b) => b.textContent.trim() === 'Ask Finder to delete',
  )
  if (!button) throw new Error('Ask Finder to delete button missing')
  return button
}

describe('TrashRefusedToastContent', () => {
  beforeEach(() => {
    vi.mocked(dismissToast).mockClear()
    vi.mocked(setSetting).mockClear()
  })

  it('default render has no a11y violations', async () => {
    const target = mountToast(() => {})
    await tick()
    await expectNoA11yViolations(target)
  })

  it('shows the sentence, the button, and the checkbox', () => {
    const target = mountToast(() => {})
    expect(target.textContent).toContain(message)
    expect(target.textContent).toContain('Ask Finder to delete')
    expect(target.textContent).toContain('Always do this')
  })

  it('asks Finder and closes the toast, remembering nothing unticked', async () => {
    const onAsk = vi.fn()
    const target = mountToast(onAsk)
    await tick()
    askButton(target).click()
    expect(onAsk).toHaveBeenCalledOnce()
    expect(dismissToast).toHaveBeenCalledWith('trash-refused')
    expect(setSetting).not.toHaveBeenCalled()
  })
})

describe('AskFinderOffer', () => {
  beforeEach(() => {
    vi.mocked(setSetting).mockClear()
  })

  it('remembers Always do this when ticked', async () => {
    const onAsk = vi.fn()
    const target = document.createElement('div')
    document.body.appendChild(target)
    mount(AskFinderOffer, { target, props: { onAsk } })
    await tick()
    const checkbox = target.querySelector<HTMLElement>('[role="checkbox"], input[type="checkbox"]')
    if (!checkbox) throw new Error('Always do this checkbox missing')
    checkbox.click()
    await tick()
    askButton(target).click()
    expect(setSetting).toHaveBeenCalledWith('fileOperations.trashThroughFinder', true)
    expect(onAsk).toHaveBeenCalledOnce()
  })
})
