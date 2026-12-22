/**
 * The card a running answer shows when it passed the user's spend threshold: the amount so far,
 * the estimate's caveat, Keep going and Stop wired to their handlers, and the link to the threshold's
 * row in Settings, which answers nothing. Its a11y lives in `AskCmdrSpendPause.a11y.test.ts`.
 */

import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushSync, mount } from 'svelte'

const { openSettingsWindow } = vi.hoisted(() => ({
  openSettingsWindow: vi.fn<(...args: unknown[]) => Promise<void>>(() => Promise.resolve()),
}))
vi.mock('#lib/settings/settings-window.js', () => ({
  openSettingsWindow,
  settingAnchorId: (id: string) => `setting-${id}`,
}))

import AskCmdrSpendPause from './AskCmdrSpendPause.svelte'

function render(): { target: HTMLElement; onKeepGoing: ReturnType<typeof vi.fn>; onStop: ReturnType<typeof vi.fn> } {
  const target = document.createElement('div')
  document.body.appendChild(target)
  const onKeepGoing = vi.fn()
  const onStop = vi.fn()
  mount(AskCmdrSpendPause, { target, props: { costMicros: 2_140_000, onKeepGoing, onStop } })
  flushSync()
  return { target, onKeepGoing, onStop }
}

function adjustLink(target: HTMLElement): HTMLButtonElement {
  const link = target.querySelector<HTMLButtonElement>('button.link-button')
  if (!link) throw new Error('the card has no link to the setting')
  return link
}

beforeEach(() => {
  document.body.innerHTML = ''
  openSettingsWindow.mockClear()
})

describe('AskCmdrSpendPause', () => {
  it('says what the answer has used so far', () => {
    expect(render().target.textContent).toContain('$2.14')
  })

  it('wires Keep going and Stop', () => {
    const { target, onKeepGoing, onStop } = render()
    const [keepGoing, stop] = [...target.querySelectorAll<HTMLButtonElement>('button')]
    keepGoing.click()
    stop.click()
    expect(onKeepGoing).toHaveBeenCalledOnce()
    expect(onStop).toHaveBeenCalledOnce()
  })
  it('opens Settings at the threshold row, and leaves the answer paused', () => {
    const { target, onKeepGoing, onStop } = render()
    adjustLink(target).click()
    expect(openSettingsWindow).toHaveBeenCalledExactlyOnceWith(
      'ask-cmdr-spend-pause',
      ['AI', 'Ask Cmdr'],
      'setting-askCmdr.spendPause',
    )
    expect(onKeepGoing).not.toHaveBeenCalled()
    expect(onStop).not.toHaveBeenCalled()
  })

  it('puts the link in the tab order after Keep going and Stop', () => {
    const { target } = render()
    const link = adjustLink(target)
    // A native, enabled `<button>` is what makes Tab, Enter, and Space work with no key handler.
    expect(link.tagName).toBe('BUTTON')
    expect(link.disabled).toBe(false)
    expect(link.tabIndex).toBe(0)
    link.focus()
    expect(document.activeElement).toBe(link)
    expect([...target.querySelectorAll('button')].map((button) => button.textContent.trim())).toEqual([
      'Keep going',
      'Stop',
      'Adjust or turn off',
    ])
  })
})
