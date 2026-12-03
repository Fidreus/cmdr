/**
 * A toast's action row follows the platform's button order (`dialogButtonOrder`), the way a
 * dialog footer does: written in macOS order, shown affirmative first on Windows and KDE, with
 * the keyboard walk (`toast-focus.ts`) visiting the buttons in the order they show.
 */

import { afterEach, describe, expect, it } from 'vitest'
import { mount, tick, unmount } from 'svelte'
import ToastContainer from './ToastContainer.svelte'
import ButtonOrderFixture from './toast-button-order-fixture.svelte'
import { addToast, clearAllToasts } from './toast-store.svelte'
import { focusNewestToast } from './toast-focus'
import { withConventions } from '#lib/platform/test-platform.js'
import type { ConventionsDesktop } from '#lib/platform/index.js'

let component: ReturnType<typeof mount> | null = null

afterEach(() => {
  if (component) void unmount(component)
  component = null
  clearAllToasts()
  document.body.innerHTML = ''
})

async function showToast(): Promise<HTMLElement> {
  const target = document.createElement('div')
  document.body.appendChild(target)
  component = mount(ToastContainer, { target })
  addToast(ButtonOrderFixture, {
    id: 'update',
    dismissal: 'persistent',
    props: { dismissive: 'Later', affirmative: 'Restart now' },
  })
  await tick()
  const row = target.querySelector<HTMLElement>('.toast-actions')
  if (!row) throw new Error('no toast action row')
  return row
}

/** Ids of the controls focus visits, starting where "Move focus to the notifications" lands. */
function walk(steps: number): string[] {
  focusNewestToast()
  const seen: string[] = []
  for (let i = 0; i < steps; i++) {
    const active = document.activeElement as HTMLElement
    seen.push(active.classList.contains('toast-close') ? 'close' : active.id)
    active.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true }))
  }
  return seen
}

const AFFIRMATIVE_FIRST: Record<ConventionsDesktop, boolean> = {
  macos: false,
  windows: true,
  gnome: false,
  kde: true,
  otherLinux: false,
}

describe.each(Object.keys(AFFIRMATIVE_FIRST) as ConventionsDesktop[])('toast buttons on %s', (desktop) => {
  const reversed = AFFIRMATIVE_FIRST[desktop]

  it(reversed ? 'shows the affirmative button first' : 'shows the dismissive button first', async () => {
    withConventions(desktop)
    const row = await showToast()
    expect(row.classList.contains('affirmative-first')).toBe(reversed)
    expect(row.getAttribute('data-focus-order')).toBe(reversed ? 'reverse' : null)
  })

  it('walks the buttons in the order they show', async () => {
    withConventions(desktop)
    await showToast()
    const shown = reversed ? ['affirmative', 'dismissive'] : ['dismissive', 'affirmative']
    expect(walk(4)).toEqual([...shown, 'close', shown[0]])
  })
})
