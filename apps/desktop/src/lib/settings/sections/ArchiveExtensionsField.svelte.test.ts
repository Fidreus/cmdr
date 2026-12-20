/**
 * Tier-3 tests for the extension lists under the Enter rows of Settings › Opening files
 * (`ArchiveExtensionsField.svelte` over `archive-extension-fields.svelte.ts`), mounted in their
 * section so the three fields check together, as they do on screen.
 *
 * The settings store is a small in-memory fake that notifies its listeners, so a save, a reset
 * (the row's ↺), and a change from another window all flow back the way they do in the app.
 */

import { describe, it, expect, vi, beforeEach } from 'vitest'
import { flushSync, mount, tick } from 'svelte'
import { withCapabilities } from '#lib/platform/test-platform.js'

vi.mock('#lib/settings/settings-store.js', async () => {
  const { fakeSettingsStore } = await import('./archive-extensions.test-helpers')
  return fakeSettingsStore.module
})

import OpeningFilesSection from './OpeningFilesSection.svelte'
import { fakeSettingsStore as store, typeAndLeave } from './archive-extensions.test-helpers'

const ZIP = 'behavior.archiveExtensions.zip'
const OOXML = 'behavior.archiveExtensions.ooxml'
const BUNDLE = 'behavior.archiveExtensions.bundle'

beforeEach(() => {
  store.reset()
  document.body.innerHTML = ''
  return withCapabilities('appBundles')
})

async function mountSection(): Promise<HTMLElement> {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mount(OpeningFilesSection, { target, props: { searchQuery: '' } })
  await tick()
  return target
}

function field(target: HTMLElement, id: string): HTMLTextAreaElement {
  const element = target.querySelector<HTMLTextAreaElement>(`textarea[id="${id}"]`)
  if (!element) throw new Error(`No field for ${id}`)
  return element
}

function problemOf(target: HTMLElement, id: string): string {
  return target.querySelector(`[id="${id}-problem"]`)?.textContent.trim() ?? ''
}

describe('ArchiveExtensionsField', () => {
  it('shows each row’s list alphabetically, with dots, in a field its row label names', async () => {
    const target = await mountSection()
    const bundle = field(target, BUNDLE)
    expect(bundle.value).toBe('.app, .bundle, .framework')
    expect(target.querySelector(`label[for="${BUNDLE}"]`)?.textContent.trim()).toBe('App bundle extensions')
    expect(field(target, ZIP).value.startsWith('.7z, .br, .bz2')).toBe(true)
  })

  it('grows and shrinks to fit its text, so the whole list shows without a scroll', async () => {
    const target = await mountSection()
    const zip = field(target, ZIP)
    // The test DOM has no layout, so the text's height is stood in for.
    let contentHeight = 66
    Object.defineProperty(zip, 'scrollHeight', { get: () => contentHeight })

    zip.value = `${zip.value}, .ktmod`
    zip.dispatchEvent(new Event('input', { bubbles: true }))
    expect(zip.style.height).toBe('66px')

    contentHeight = 22
    zip.value = '.zip'
    zip.dispatchEvent(new Event('input', { bubbles: true }))
    expect(zip.style.height).toBe('22px')
  })

  it('shows the stored edits merged into the built-ins', async () => {
    store.values.set(OOXML, ['+ktmod', '-cbr'])
    const target = await mountSection()
    const value = field(target, OOXML).value
    expect(value).toContain('.ktmod')
    expect(value).not.toContain('.cbr,')
  })

  it('applies the quiet fixes on leaving, and saves the row as its edits', async () => {
    const target = await mountSection()
    const bundle = field(target, BUNDLE)
    typeAndLeave(bundle, 'APP,, bundle ,framework, .Plugin, plugin')

    expect(bundle.value).toBe('.app, .bundle, .framework, .plugin')
    expect(store.setSetting).toHaveBeenCalledExactlyOnceWith(BUNDLE, ['+plugin'])
    expect(problemOf(target, BUNDLE)).toBe('')
  })

  it('saves nothing while typing, only on leaving', async () => {
    const target = await mountSection()
    const bundle = field(target, BUNDLE)
    bundle.value = '.app, .plug'
    bundle.dispatchEvent(new Event('input', { bubbles: true }))
    flushSync()
    expect(store.setSetting).not.toHaveBeenCalled()
  })

  it('shows a cross-row clash on BOTH rows and saves neither, keeping the last valid lists', async () => {
    store.values.set(ZIP, ['+war'])
    const target = await mountSection()
    const zip = field(target, ZIP)
    typeAndLeave(zip, `${zip.value}, .cbz`)

    expect(problemOf(target, ZIP)).toBe('.cbz is also in “Document and package extensions”. Keep it in one list.')
    expect(problemOf(target, OOXML)).toBe('.cbz is also in “Archive extensions”. Keep it in one list.')
    expect(zip.getAttribute('aria-invalid')).toBe('true')
    expect(field(target, OOXML).getAttribute('aria-invalid')).toBe('true')
    expect(zip.getAttribute('aria-describedby')).toBe(`${ZIP}-problem`)
    expect(target.querySelector(`[id="${ZIP}-problem"]`)?.getAttribute('role')).toBe('alert')
    expect(store.setSetting).not.toHaveBeenCalled()
    expect(store.values.get(ZIP)).toEqual(['+war'])
  })

  it('saves both rows once the clash is fixed in the other one', async () => {
    const target = await mountSection()
    const zip = field(target, ZIP)
    typeAndLeave(zip, `${zip.value}, .cbz`)

    const ooxml = field(target, OOXML)
    // Typing re-checks while a problem shows, so the messages go before the field is left.
    ooxml.value = ooxml.value.replace('.cbz, ', '')
    ooxml.dispatchEvent(new Event('input', { bubbles: true }))
    flushSync()
    expect(problemOf(target, ZIP)).toBe('')
    expect(store.setSetting).not.toHaveBeenCalled()

    ooxml.dispatchEvent(new FocusEvent('blur'))
    flushSync()
    expect(store.values.get(ZIP)).toEqual(['+cbz'])
    expect(store.values.get(OOXML)).toEqual(['-cbz'])
  })

  it('says why .exe, a space, or a lone dot can’t be saved', async () => {
    const target = await mountSection()
    const bundle = field(target, BUNDLE)
    typeAndLeave(bundle, '.app, .exe')
    expect(problemOf(target, BUNDLE)).toBe(
      '.exe can’t be added here. Cmdr already browses the .exe files that hold an archive.',
    )
    typeAndLeave(bundle, '.app, .my app')
    expect(problemOf(target, BUNDLE)).toBe(
      '“.my app” can’t be an extension. Take out any spaces, slashes, and extra dots.',
    )
    typeAndLeave(bundle, '.app, .')
    expect(problemOf(target, BUNDLE)).toBe(
      'A dot on its own isn’t an extension. Add the rest of the extension after it, or remove it.',
    )
    expect(store.setSetting).not.toHaveBeenCalled()
  })

  it('resets a row to its built-ins through the row’s ↺', async () => {
    store.values.set(BUNDLE, ['+plugin'])
    const target = await mountSection()
    expect(field(target, BUNDLE).value).toContain('.plugin')

    const row = field(target, BUNDLE).closest('.setting-row')
    const reset = row?.querySelector<HTMLButtonElement>('.reset-button')
    expect(reset).not.toBeNull()
    reset?.click()
    flushSync()

    expect(store.resetSetting).toHaveBeenCalledWith(BUNDLE)
    expect(field(target, BUNDLE).value).toBe('.app, .bundle, .framework')
  })

  it('clears the stored edits, not stores an empty list, when a row goes back to its built-ins', async () => {
    store.values.set(BUNDLE, ['+plugin'])
    const target = await mountSection()
    typeAndLeave(field(target, BUNDLE), '.app, .bundle, .framework')
    expect(store.resetSetting).toHaveBeenCalledExactlyOnceWith(BUNDLE)
    expect(store.values.has(BUNDLE)).toBe(false)
  })

  it('follows a change from another window', async () => {
    const target = await mountSection()
    store.setSetting(OOXML, ['+ktmod'])
    flushSync()
    expect(field(target, OOXML).value).toContain('.ktmod')
  })

  it('checks no hidden bundle row where the OS has no app bundles, so `.bundle` in Archives saves', async () => {
    withCapabilities()
    const target = await mountSection()
    const zip = field(target, ZIP)
    typeAndLeave(zip, `${zip.value}, .bundle`)
    expect(problemOf(target, ZIP)).toBe('')
    expect(store.values.get(ZIP)).toEqual(['+bundle'])
  })

  it('keeps the alert in the accessibility tree while empty, and doesn’t change it on every keystroke', async () => {
    const target = await mountSection()
    const alert = target.querySelector<HTMLElement>(`[id="${BUNDLE}-problem"]`)
    expect(alert?.getAttribute('role')).toBe('alert')
    // Hidden visually, never with `display: none`, which would drop it from the accessibility tree.
    expect(alert?.classList.contains('sr-only')).toBe(true)
    const bundle = field(target, BUNDLE)
    typeAndLeave(bundle, '.app, .my app')
    const shown = problemOf(target, BUNDLE)
    expect(shown).toContain('.my app')
    expect(alert?.classList.contains('sr-only')).toBe(false)
    // Still wrong while typing: the message stays as it was, so it isn't read out again.
    bundle.value = '.app, .my appx'
    bundle.dispatchEvent(new Event('input', { bubbles: true }))
    flushSync()
    expect(problemOf(target, BUNDLE)).toBe(shown)
    // Fixed: it goes at once.
    bundle.value = '.app, .myapp'
    bundle.dispatchEvent(new Event('input', { bubbles: true }))
    flushSync()
    expect(problemOf(target, BUNDLE)).toBe('')
  })

  it('has no bundle field where the OS has no app bundles', async () => {
    withCapabilities()
    const target = await mountSection()
    expect(target.querySelector(`textarea[id="${BUNDLE}"]`)).toBeNull()
    expect(target.querySelector(`textarea[id="${ZIP}"]`)).not.toBeNull()
  })
})
