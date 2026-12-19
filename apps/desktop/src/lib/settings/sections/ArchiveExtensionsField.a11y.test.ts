/**
 * Tier-3 a11y audit for `ArchiveExtensionsField.svelte`, in its row on the Opening files page (its
 * `SettingRow` supplies the label): the plain list, a cross-row clash, and an item that can't be
 * an extension. Behavior is pinned in `ArchiveExtensionsField.svelte.test.ts`.
 */

import { describe, it, expect, vi, beforeEach } from 'vitest'
import { mount, tick } from 'svelte'
import { withCapabilities } from '#lib/platform/test-platform.js'
import { expectNoA11yViolations } from '#lib/test-a11y.js'

vi.mock('#lib/settings/settings-store.js', async () => {
  const { fakeSettingsStore } = await import('./archive-extensions.test-helpers')
  return fakeSettingsStore.module
})

import OpeningFilesSection from './OpeningFilesSection.svelte'
import { fakeSettingsStore as store, typeAndLeave } from './archive-extensions.test-helpers'

const ZIP = 'behavior.archiveExtensions.zip'

beforeEach(() => {
  store.reset()
  document.body.innerHTML = ''
  return withCapabilities('appBundles')
})

/** The Opening files page, and the Archives list's row in it. */
async function mountZipRow(): Promise<{ row: HTMLElement; field: HTMLTextAreaElement }> {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mount(OpeningFilesSection, { target, props: { searchQuery: '' } })
  await tick()
  const field = target.querySelector<HTMLTextAreaElement>(`textarea[id="${ZIP}"]`)
  const row = field?.closest<HTMLElement>('.setting-row')
  if (!field || !row) throw new Error('No Archives list row')
  return { row, field }
}

describe('ArchiveExtensionsField a11y', () => {
  it('has no a11y violations showing a list', async () => {
    const { row } = await mountZipRow()
    await expectNoA11yViolations(row)
  })

  it('has no a11y violations with a clash shown', async () => {
    const { row, field } = await mountZipRow()
    typeAndLeave(field, `${field.value}, .cbz`)
    expect(field.getAttribute('aria-invalid')).toBe('true')
    await expectNoA11yViolations(row)
  })

  it('has no a11y violations with an item that can’t be an extension', async () => {
    const { row, field } = await mountZipRow()
    typeAndLeave(field, '.zip, .my archive')
    expect(row.querySelector('[role="alert"]')?.textContent.trim()).not.toBe('')
    await expectNoA11yViolations(row)
  })
})
