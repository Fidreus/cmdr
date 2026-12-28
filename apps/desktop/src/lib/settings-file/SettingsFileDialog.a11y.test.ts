/**
 * Tier 3 a11y tests for `SettingsFileDialog.svelte` over every gallery state, plus what the dialog
 * owns: a reflex Return imports nothing, and a running import can't be answered twice.
 */

import { describe, expect, it, vi } from 'vitest'
import { mount, tick } from 'svelte'
import { expectNoA11yViolations } from '#lib/test-a11y.js'
import { settingsFileFixtures } from '#lib/dialog-gallery/fixtures/settings-file.js'
import SettingsFileDialog from './SettingsFileDialog.svelte'

vi.mock('#lib/tauri-commands/index.js', async (importActual) => ({
  ...(await importActual<typeof import('#lib/tauri-commands/index.js')>()),
  notifyDialogOpened: vi.fn(() => Promise.resolve()),
  notifyDialogClosed: vi.fn(() => Promise.resolve()),
}))

async function mountState(state: string) {
  const fixture = settingsFileFixtures[state]
  if (fixture === undefined) throw new Error(`no fixture ${state}`)
  const target = document.createElement('div')
  document.body.appendChild(target)
  const onConfirm = vi.fn()
  const onClose = vi.fn()
  mount(SettingsFileDialog, { target, props: { ...fixture, onConfirm, onClose } })
  await tick()
  const buttons = [...target.querySelectorAll<HTMLButtonElement>('.modal-footer-actions button')]
  return { target, onConfirm, onClose, buttons }
}

describe('SettingsFileDialog a11y', () => {
  for (const state of Object.keys(settingsFileFixtures)) {
    it(`${state} has no a11y violations`, async () => {
      const { target } = await mountState(state)
      await expectNoA11yViolations(target)
      target.remove()
    })
  }
})

describe('SettingsFileDialog behaviour', () => {
  it('names what changes, what’s the person’s to set, what’s skipped and why, and the backup’s folder', async () => {
    const { target } = await mountState('review')
    const text = target.textContent
    for (const expected of [
      'Settings that change',
      'Striped rows: on',
      'Light or dark mode: Dark',
      ': no key',
      'Backup (sftp://test_user_1@testnas.local:22)',
      'Letters for 2 locations',
      'Set these yourself (5)',
      'Use the trash: off',
      'Which app opens which files (3)',
      'The key file for Backup (sftp://test_user_1@testnas.local:22)',
      'listing.futureSetting: this version of Cmdr doesn’t know it',
      'And 12 more',
      'settings-backups/2026-12-28_10-00-00',
    ]) {
      expect(text).toContain(expected)
    }
    expect(text).not.toContain('TextEdit.app')
    target.remove()
  })

  it('folds a long list behind its count, and never the servers', async () => {
    const { target } = await mountState('review')
    const open = Object.fromEntries<boolean>(
      [...target.querySelectorAll('details')].map((group) => [
        group.querySelector('summary')?.textContent.trim() ?? '',
        group.open,
      ]),
    )
    expect(open).toMatchObject({
      'Settings that change (5)': false,
      'Keyboard shortcuts that change (2)': true,
      'New servers (4)': true,
      'Set these yourself (5)': false,
      'Skipped (17)': false,
    })
    target.remove()
    // Alone, it's the whole summary.
    const alone = await mountState('reviewSmall')
    expect(alone.target.querySelector('details')?.open).toBe(true)
    alone.target.remove()
  })

  it('writes values as Settings does, and keeps two keys apart', async () => {
    const { target } = await mountState('review')
    expect(target.textContent).toContain('Text size: 125%')
    expect(target.textContent).toContain('Network timeout: 45s')
    expect(target.textContent).toContain('Copy: F5, F15')
    target.remove()
  })

  it('speaks of server passwords only when servers came in', async () => {
    const without = await mountState('imported')
    expect(without.target.textContent).not.toContain('assword')
    without.target.remove()
    const withServers = await mountState('importedServers')
    expect(withServers.target.textContent).toContain('a new server may ask for one')
    withServers.target.remove()
  })

  it('marks no default button on the review, and focuses Cancel', async () => {
    const { target, buttons } = await mountState('review')
    await new Promise((resolve) => setTimeout(resolve))
    expect(target.querySelector('[data-dialog-default]')).toBeNull()
    expect(document.activeElement?.textContent.trim()).toBe('Cancel')
    expect(buttons.map((button) => button.textContent.trim()).sort()).toEqual(['Cancel', 'Import'])
    target.remove()
  })

  it('offers no Import when there’s nothing to import', async () => {
    const { target, buttons } = await mountState('nothing')
    expect(buttons.map((button) => button.textContent.trim())).toEqual(['Close'])
    target.remove()
  })

  it('goes dead while the import runs', async () => {
    const { target, buttons } = await mountState('applying')
    expect(buttons.every((button) => button.disabled)).toBe(true)
    target.remove()
  })
})
