/**
 * Tier 3 a11y + behavior tests for `AttributesCompleteToastContent.svelte`: the toast after a
 * Change attributes run, with Undo when the operation log recorded the run.
 */

import { describe, it, vi, expect, beforeEach } from 'vitest'
import { mount, tick } from 'svelte'

import AttributesCompleteToastContent from './AttributesCompleteToastContent.svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'
import { dismissToast } from '#lib/ui/toast/index.js'
import { runAttributesUndo } from './attributes-undo'

vi.mock('#lib/ui/toast/index.js', () => ({
  dismissToast: vi.fn(),
}))
vi.mock('./attributes-undo', () => ({
  runAttributesUndo: vi.fn(() => Promise.resolve()),
}))

const message = 'Changed the attributes of 3 items.'

function mountToast(undoable: boolean): HTMLElement {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mount(AttributesCompleteToastContent, {
    target,
    props: { toastId: 'attributes-complete-op-1', message, operationId: 'op-1', undoable },
  })
  return target
}

function undoButton(target: HTMLElement): HTMLButtonElement | undefined {
  return Array.from(target.querySelectorAll('button')).find((b) => b.textContent.trim() === 'Undo')
}

describe('AttributesCompleteToastContent', () => {
  beforeEach(() => {
    vi.mocked(dismissToast).mockClear()
    vi.mocked(runAttributesUndo).mockClear()
  })

  it('has no a11y violations with Undo', async () => {
    const target = mountToast(true)
    await tick()
    await expectNoA11yViolations(target)
  })

  it('has no a11y violations without Undo', async () => {
    const target = mountToast(false)
    await tick()
    await expectNoA11yViolations(target)
  })

  it('shows the message, and Undo only when the run was recorded', () => {
    expect(mountToast(true).textContent).toContain(message)
    expect(undoButton(mountToast(false))).toBeUndefined()
  })

  it('Undo closes the toast and undoes the run', async () => {
    const target = mountToast(true)
    await tick()
    const button = undoButton(target)
    if (!button) throw new Error('Undo button missing')
    button.click()
    expect(dismissToast).toHaveBeenCalledWith('attributes-complete-op-1')
    expect(runAttributesUndo).toHaveBeenCalledWith('op-1')
  })
})
