/**
 * `BackgroundCloseDialog.svelte`: the approved copy, and which answer each way out gives.
 */

import { describe, it, expect, vi, beforeEach } from 'vitest'
import { mount, tick } from 'svelte'

// The macOS wording, where the item lives in the menu bar.
vi.hoisted(() => {
  vi.stubGlobal('__CMDR_PLATFORM__', 'macos')
})

import BackgroundCloseDialog from './BackgroundCloseDialog.svelte'

vi.mock('#lib/tauri-commands/index.js', () => ({
  notifyDialogOpened: vi.fn(() => Promise.resolve()),
  notifyDialogClosed: vi.fn(() => Promise.resolve()),
}))

async function render(forAgents = false) {
  const onKeepRunning = vi.fn()
  const onQuit = vi.fn()
  const target = document.createElement('div')
  document.body.appendChild(target)
  mount(BackgroundCloseDialog, { target, props: { onKeepRunning, onQuit, forAgents } })
  await tick()
  return { target, onKeepRunning, onQuit }
}

function button(target: HTMLElement, text: string): HTMLButtonElement {
  const found = Array.from(target.querySelectorAll('button')).find((b) => b.textContent.trim() === text)
  if (!found) throw new Error(`no "${text}" button`)
  return found
}

describe('BackgroundCloseDialog', () => {
  beforeEach(() => {
    document.body.innerHTML = ''
  })

  it('says where Cmdr went and how to get it back', async () => {
    const { target } = await render()
    expect(target.textContent).toContain('Cmdr keeps running in the menu bar')
    expect(target.textContent).toContain('click its icon in the menu bar')
  })

  it('says agents are why Cmdr stays when background mode is off', async () => {
    const { target } = await render(true)
    expect(target.textContent).toContain('keeps running so an agent can reach it')
    expect(target.textContent).toContain('click its icon in the menu bar')
    const plain = await render(false)
    expect(plain.target.textContent).not.toContain('an agent')
  })

  it('“Got it” keeps Cmdr running', async () => {
    const { target, onKeepRunning, onQuit } = await render()
    button(target, 'Got it').click()
    expect(onKeepRunning).toHaveBeenCalledOnce()
    expect(onQuit).not.toHaveBeenCalled()
  })

  it('“Quit Cmdr” quits', async () => {
    const { target, onKeepRunning, onQuit } = await render()
    button(target, 'Quit Cmdr').click()
    expect(onQuit).toHaveBeenCalledOnce()
    expect(onKeepRunning).not.toHaveBeenCalled()
  })

  it('Escape lets the close go on, the answer that loses nothing', async () => {
    const { onKeepRunning, onQuit } = await render()
    document.activeElement?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
    await tick()
    expect(onKeepRunning).toHaveBeenCalled()
    expect(onQuit).not.toHaveBeenCalled()
  })
})
