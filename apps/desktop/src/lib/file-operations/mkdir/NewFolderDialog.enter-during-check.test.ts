/**
 * Enter pressed while the name check hasn't answered for the text in the field yet (#1501).
 *
 * ❗ Typing a bad name, fixing it, and pressing Enter at once did nothing: the press read the
 * old name's error (the 100 ms debounce, then the clash lookup round trip, hadn't caught up)
 * and was dropped. Enter now waits for the answer about the text it saw, then submits if
 * that text is fine, and never submits on an earlier text's "fine".
 */

import { beforeEach, describe, expect, it, vi } from 'vitest'
import { mount, tick } from 'svelte'
import NewFolderDialog from './NewFolderDialog.svelte'
import { createDirectory, findFileIndex } from '#lib/tauri-commands/index.js'

vi.mock('#lib/tauri-commands/index.js', () => ({
  notifyDialogOpened: vi.fn(() => Promise.resolve()),
  notifyDialogClosed: vi.fn(() => Promise.resolve()),
  createDirectory: vi.fn(() => Promise.resolve()),
  findFileIndex: vi.fn(() => Promise.resolve(null)),
  getAiStatus: vi.fn(() => Promise.resolve('unavailable')),
  getFileAt: vi.fn(() => Promise.resolve(null)),
  getNameRules: vi.fn(() => Promise.reject(new Error('not in tests'))),
  streamFolderSuggestions: vi.fn(() => ({ promise: Promise.resolve(), cancel: () => Promise.resolve() })),
  onDirectoryDiff: vi.fn(() => Promise.resolve(() => {})),
}))

vi.mock('#lib/error-reporter/breadcrumbs.js', () => ({ recordBreadcrumb: vi.fn() }))

function mountDialog(onCreated: (name: string) => void): HTMLElement {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mount(NewFolderDialog, {
    target,
    props: {
      initiator: 'user',
      currentPath: '/Users/test_user_1/projects',
      listingId: 'listing-1',
      showHiddenFiles: false,
      initialName: '',
      onCreated,
      onCancel: () => {},
    },
  })
  return target
}

async function settle(): Promise<void> {
  for (let i = 0; i < 12; i++) {
    await tick()
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
}

function input(target: HTMLElement): HTMLInputElement {
  const field = target.querySelector('input')
  if (!field) throw new Error('name field missing')
  return field
}

function type(target: HTMLElement, value: string): void {
  const field = input(target)
  field.value = value
  field.dispatchEvent(new Event('input', { bubbles: true }))
}

function pressEnter(target: HTMLElement): void {
  input(target).dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))
}

function errorShown(target: HTMLElement): boolean {
  return target.querySelector('[role="alert"]') !== null
}

/** Holds every clash lookup until the test answers it, the way a slow round trip does. */
function delayLookups(): { answer: (index: number | null) => void } {
  const pending: ((index: number | null) => void)[] = []
  vi.mocked(findFileIndex).mockImplementation(
    () =>
      new Promise<number | null>((resolve) => {
        pending.push(resolve)
      }),
  )
  return {
    answer: (index) => {
      for (const resolve of pending.splice(0)) resolve(index)
    },
  }
}

describe('NewFolderDialog: Enter while the name check is catching up', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    vi.mocked(findFileIndex).mockImplementation(() => Promise.resolve(null))
  })

  it('submits the fixed name once its check answers, without a second Enter', async () => {
    const onCreated = vi.fn()
    const target = mountDialog(onCreated)
    await settle()

    type(target, 'drafts/old')
    await vi.waitFor(() => {
      expect(errorShown(target)).toBe(true)
    })

    const lookups = delayLookups()
    type(target, 'drafts')
    pressEnter(target)
    await settle()
    expect(createDirectory, 'nothing is created before the check answers').not.toHaveBeenCalled()

    lookups.answer(null)
    await settle()
    expect(createDirectory).toHaveBeenCalledExactlyOnceWith(
      '/Users/test_user_1/projects',
      'drafts',
      undefined,
      'user',
      expect.anything(),
    )
    expect(onCreated).toHaveBeenCalledExactlyOnceWith('drafts')
  })

  it('does not submit a name that is still invalid once its check answers', async () => {
    const target = mountDialog(vi.fn())
    await settle()

    type(target, 'drafts/old')
    await vi.waitFor(() => {
      expect(errorShown(target)).toBe(true)
    })
    pressEnter(target)
    await settle()

    expect(createDirectory).not.toHaveBeenCalled()
    expect(errorShown(target)).toBe(true)
  })

  it('does not submit on an earlier name’s “fine” when the new text clashes', async () => {
    const target = mountDialog(vi.fn())
    await settle()

    type(target, 'drafts')
    await vi.waitFor(() => {
      expect(findFileIndex).toHaveBeenCalledWith('listing-1', 'drafts', false)
    })
    await settle()

    const lookups = delayLookups()
    type(target, 'photos')
    pressEnter(target)
    await settle()
    lookups.answer(4)
    await settle()

    expect(createDirectory).not.toHaveBeenCalled()
    expect(errorShown(target)).toBe(true)
  })
})
