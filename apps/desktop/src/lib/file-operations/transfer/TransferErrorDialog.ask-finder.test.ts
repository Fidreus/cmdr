/**
 * A trash a cloud drive refused (cmdr-reports#164): the error dialog's one primary
 * action is "Ask Finder to delete", and Close steps back to secondary while it's up.
 * Enter still closes: the transfer error's safe answer stays Close.
 */

import { afterEach, describe, expect, it, vi, onTestFinished } from 'vitest'
import { flushSync, mount, unmount } from 'svelte'
import TransferErrorDialog from './TransferErrorDialog.svelte'
import type { WriteOperationError } from '#lib/file-explorer/types.js'
import { withCapabilities } from '#lib/platform/test-platform.js'

vi.mock('#lib/tauri-commands/index.js', () => ({
  notifyDialogOpened: vi.fn(() => Promise.resolve()),
  notifyDialogClosed: vi.fn(() => Promise.resolve()),
  openExternalUrl: vi.fn(() => Promise.resolve()),
  openSystemSettingsUrl: vi.fn(() => Promise.resolve()),
}))

const refusedByCloud: WriteOperationError = {
  type: 'trash_refused',
  itemCount: 1,
  reason: 'cloudDriveRefused',
  message: 'os words',
  finderMayTrash: ['/cloud/a.txt'],
}

let mounted: ReturnType<typeof mount> | null = null

afterEach(() => {
  if (mounted) void unmount(mounted)
  mounted = null
  document.body.innerHTML = ''
})

function render(error: WriteOperationError, onAskFinder?: () => void): HTMLElement {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mounted = mount(TransferErrorDialog, {
    target,
    props: { operationType: 'trash', error, onClose: vi.fn(), ...(onAskFinder ? { onAskFinder } : {}) },
  })
  flushSync()
  return target
}

function button(target: HTMLElement, label: string): HTMLButtonElement {
  const found = Array.from(target.querySelectorAll('button')).find((b) => b.textContent.trim().startsWith(label))
  if (!found) throw new Error(`${label} button missing`)
  return found
}

describe('the cloud-drive refusal dialog', () => {
  it('makes Ask Finder to delete the one primary action', () => {
    onTestFinished(withCapabilities('askFinderToTrash'))
    const onAskFinder = vi.fn()
    const target = render(refusedByCloud, onAskFinder)

    const ask = button(target, 'Ask Finder to delete')
    expect(ask.classList.contains('btn-primary')).toBe(true)
    expect(button(target, 'Close').classList.contains('btn-primary')).toBe(false)
    expect(target.querySelectorAll('button.btn-primary')).toHaveLength(1)

    ask.click()
    expect(onAskFinder).toHaveBeenCalledOnce()
  })

  it('keeps Close primary when there is nothing to ask Finder about', () => {
    onTestFinished(withCapabilities('askFinderToTrash'))
    const target = render({ ...refusedByCloud, finderMayTrash: [] }, vi.fn())

    expect(target.textContent).not.toContain('Ask Finder to delete')
    expect(button(target, 'Close').classList.contains('btn-primary')).toBe(true)
  })
})
