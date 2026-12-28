/** Tier 3 a11y test for `SettingsFileDialogs.svelte`: the mount site shows what the flow holds. */

import { expect, it, vi } from 'vitest'
import { flushSync, mount, unmount } from 'svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'
import { settingsFileFixtures } from '#lib/dialog-gallery/fixtures/settings-file.js'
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
