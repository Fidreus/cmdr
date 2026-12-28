/** Tier 3 a11y test for `SettingsFileDialogs.svelte`: the mount site shows what the flow holds. */

import { expect, it, vi } from 'vitest'
import { flushSync, mount, unmount } from 'svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'
import { settingsFileFixtures } from '#lib/dialog-gallery/fixtures/settings-file.js'
import { withConventions } from '#lib/platform/test-platform.js'
import SettingsFileDialogs from './SettingsFileDialogs.svelte'
import { closeSettingsFileDialog, settingsFileFlow } from './settings-file-flow.svelte'

vi.mock('#lib/tauri-commands/index.js', async (importActual) => ({
  ...(await importActual<typeof import('#lib/tauri-commands/index.js')>()),
  notifyDialogOpened: vi.fn(() => Promise.resolve()),
  notifyDialogClosed: vi.fn(() => Promise.resolve()),
}))

it('shows nothing until there’s something to say, then a dialog without a11y violations', async () => {
  const component = mount(SettingsFileDialogs, { target: document.body })
  flushSync()
  expect(document.querySelector('[aria-modal="true"]')).toBeNull()

  settingsFileFlow.view = settingsFileFixtures.imported?.view ?? null
  flushSync()
  const dialog = document.querySelector('[aria-modal="true"]')
  expect(dialog).not.toBeNull()
  await expectNoA11yViolations(document.body)

  closeSettingsFileDialog()
  flushSync()
  expect(document.querySelector('[aria-modal="true"]')).toBeNull()
  await unmount(component)
})

it('keeps the keyboard when the answer takes the place of the question and its focused button', async () => {
  // On the Mac no button of these dialogs takes focus by itself, so nothing else picks it up.
  const restore = withConventions('macos')
  const target = document.createElement('div')
  document.body.appendChild(target)
  const summary = settingsFileFixtures.review?.view
  if (summary?.kind !== 'review') throw new Error('no review fixture')
  settingsFileFlow.view = summary
  mount(SettingsFileDialogs, { target })
  await vi.waitFor(() => {
    expect(target.contains(document.activeElement)).toBe(true)
  })
  const confirm = [...target.querySelectorAll<HTMLButtonElement>('.modal-footer-actions button')].at(-1)
  confirm?.focus()
  for (const view of [
    { ...summary, applying: true },
    { kind: 'imported', backupFolder: '/data', newServers: false } as const,
  ]) {
    settingsFileFlow.view = view
    flushSync()
    await vi.waitFor(() => {
      expect(target.contains(document.activeElement)).toBe(true)
    })
  }
  settingsFileFlow.view = null
  target.remove()
  restore()
})
