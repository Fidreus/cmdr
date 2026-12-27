/** The corner item, its list, and the dialogs, mounted: what's focused, what Return does, what stays put. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushSync, mount, tick, unmount, type Component } from 'svelte'
import { withPlatform } from '#lib/platform/test-platform.js'
import { expectNoA11yViolations } from '#lib/test-a11y.js'
import type { RemoteEdit } from '#lib/ipc/bindings.js'

const m = vi.hoisted(() => ({
  setAuto: vi.fn<(id: string, enabled: boolean) => Promise<void>>(() => Promise.resolve()),
  upload: vi.fn<(id: string) => Promise<void>>(() => Promise.resolve()),
}))
vi.mock('#lib/tauri-commands/index.js', () => ({
  notifyDialogOpened: () => Promise.resolve(),
  notifyDialogClosed: () => Promise.resolve(),
  setRemoteEditAutoUpload: m.setAuto,
  uploadRemoteEditNow: m.upload,
}))
vi.mock('#lib/file-explorer/navigation/navigate-and-select.js', () => ({ revealPathInBestPane: vi.fn() }))
vi.mock('#lib/file-compare/open-compare.js', () => ({ openCompareWindow: vi.fn() }))
vi.mock('#lib/stores/volume-store.svelte.js', () => ({ getVolumes: () => [] }))

import { conflictFixtures, putBackFixtures, stopEditFixtures } from '#lib/dialog-gallery/fixtures/remote-edit.js'
import ConflictDialog from './ConflictDialog.svelte'
import OpeningManyToastContent from './OpeningManyToastContent.svelte'
import OpeningToastContent from './OpeningToastContent.svelte'
import PutBackDialog from './PutBackDialog.svelte'
import RemoteEditDialogs from './RemoteEditDialogs.svelte'
import RemoteEditIndicator from './RemoteEditIndicator.svelte'
import RemoteEditList from './RemoteEditList.svelte'
import RemoteEditRow from './RemoteEditRow.svelte'
import RemoteEditToastContent from './RemoteEditToastContent.svelte'
import StopEditDialog from './StopEditDialog.svelte'
import { registerFocusHome } from '#lib/ui/focus-restore.js'
import { editFixture, editFixtures } from './edit-fixtures'
import { adoptEdits, openRemoteEditList, remoteEditState, resetRemoteEdits } from './remote-edit-state.svelte'

let target: HTMLDivElement
let mounted: Record<string, unknown>[] = []

// eslint-disable-next-line @typescript-eslint/no-explicit-any -- any component, with fixture props the gallery types
function show(component: Component<any>, props: Record<string, unknown> = {}): HTMLDivElement {
  mounted.push(mount(component, { target, props }) as Record<string, unknown>)
  flushSync()
  return target
}

const list = (edits: RemoteEdit[]): void => {
  adoptEdits(edits, [])
  flushSync()
}
const buttonNamed = (name: string): HTMLButtonElement => {
  const found = [...target.querySelectorAll('button')].find((button) => button.textContent.trim() === name)
  if (found === undefined) throw new Error(`no button “${name}”`)
  return found
}
const settle = async (): Promise<void> => {
  for (let i = 0; i < 4; i++) await tick()
}

let restorePlatform: () => void
beforeEach(() => {
  restorePlatform = withPlatform('macos')
  target = document.createElement('div')
  document.body.append(target)
})
afterEach(async () => {
  for (const one of mounted) await unmount(one)
  mounted = []
  target.remove()
  resetRemoteEdits()
  restorePlatform()
  vi.clearAllMocks()
})

describe('the corner item', () => {
  it('shows only while a file is listed', () => {
    show(RemoteEditIndicator)
    expect(target.querySelector('button')).toBeNull()
    list([editFixture({ sessionId: 'a', listed: false, status: { type: 'opening', done: 0, total: null } })])
    expect(target.querySelector('button')).toBeNull()
    list([editFixture({ sessionId: 'a' })])
    expect(target.querySelector('button')?.textContent).toContain('Editing 1 file')
    list([])
    expect(target.querySelector('button')).toBeNull()
  })

  it('names itself by its visible words', () => {
    show(RemoteEditIndicator)
    list([editFixture({ sessionId: 'a', status: { type: 'waiting' } })])
    expect(target.querySelector('button')?.getAttribute('aria-label')).toMatch(/^Waiting to save back/)
  })

  it('says “Saving back…” only of an upload that lasts', () => {
    vi.useFakeTimers()
    show(RemoteEditIndicator)
    list([editFixture({ sessionId: 'a', status: { type: 'uploading', done: 0, total: 9 } })])
    expect(target.textContent).toContain('Editing 1 file')
    vi.advanceTimersByTime(700)
    flushSync()
    expect(target.textContent).toContain('Saving back…')
    vi.useRealTimers()
  })

  it('keeps Enter from the panes behind it', () => {
    show(RemoteEditIndicator)
    list([editFixture({ sessionId: 'a' })])
    const heard = vi.fn()
    document.addEventListener('keydown', heard)
    const chip = target.querySelector('button')
    chip?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))
    expect(heard).not.toHaveBeenCalled()
    chip?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }))
    expect(heard).toHaveBeenCalledOnce()
    document.removeEventListener('keydown', heard)
  })
})

describe('the list', () => {
  const unsent = editFixture({
    sessionId: 'a',
    hasUnsent: true,
    status: { type: 'unsent', saves: 1, reason: 'manual' },
  })
  const uploading = editFixture({ sessionId: 'a', hasUnsent: true, status: { type: 'uploading', done: 1, total: 9 } })

  async function openWith(edits: RemoteEdit[], focus: string | null = null): Promise<void> {
    show(RemoteEditIndicator)
    list(edits)
    openRemoteEditList(focus)
    flushSync()
    await settle()
  }

  it('keeps focus on the same button while the file moves on', async () => {
    await openWith([unsent])
    buttonNamed('Show in pane').focus()
    list([uploading])
    await settle()
    expect(document.activeElement).toBe(buttonNamed('Show in pane'))
  })

  it('keeps focus in the row when the pressed button goes', async () => {
    await openWith([editFixture({ sessionId: 'z' }), unsent])
    const upload = buttonNamed('Upload now')
    upload.focus()
    upload.click()
    expect(m.upload).toHaveBeenCalledExactlyOnceWith('a')
    list([editFixture({ sessionId: 'z' }), uploading])
    await settle()
    expect(document.activeElement?.closest('[data-edit-row]')?.getAttribute('data-edit-row')).toBe('a')
  })

  it('opens on the file it was asked for', async () => {
    await openWith([editFixture({ sessionId: 'z' }), unsent], 'a')
    expect(document.activeElement?.closest('[data-edit-row]')?.getAttribute('data-edit-row')).toBe('a')
  })

  it('switches one file’s automatic upload', async () => {
    await openWith([unsent])
    target.querySelector<HTMLInputElement>('input[role="switch"]')?.click()
    await settle()
    expect(m.setAuto).toHaveBeenCalledExactlyOnceWith('a', false)
  })

  const conflict = editFixture({
    sessionId: 'c',
    hasUnsent: true,
    status: { type: 'conflict', conflict: 1, server: { size: 1, modifiedAt: 1 }, about: 'edit' },
  })
  const rows = (): (string | null)[] =>
    [...target.querySelectorAll('[data-edit-row]')].map((row) => row.getAttribute('data-edit-row'))

  it('puts trouble first, and moves no row while it’s open', async () => {
    const fine = editFixture({ sessionId: 'fine' })
    const waiting = editFixture({ sessionId: 'w', status: { type: 'waiting' } })
    await openWith([fine, unsent, waiting, conflict])
    expect(rows()).toEqual(['c', 'w', 'a', 'fine'])
    list([{ ...conflict, sessionId: 'fine' }, uploading, waiting, { ...conflict, status: { type: 'clean' } }])
    expect(rows()).toEqual(['c', 'w', 'a', 'fine'])
    list([{ ...conflict, sessionId: 'new' }, uploading, waiting])
    expect(rows()).toEqual(['w', 'a', 'new'])
  })

  it('opens on the file the corner spoke of', async () => {
    show(RemoteEditIndicator)
    // “Edits not saved back” is about the unsent one, though the waiting one stands above it.
    list([editFixture({ sessionId: 'w', status: { type: 'waiting' } }), unsent])
    target.querySelector('button')?.click()
    flushSync()
    await settle()
    expect(document.activeElement?.closest('[data-edit-row]')?.getAttribute('data-edit-row')).toBe('a')
  })

  describe('gives the keyboard back', () => {
    let pane: HTMLDivElement
    let leaveHome: () => void
    beforeEach(() => {
      pane = document.createElement('div')
      pane.tabIndex = 0
      document.body.append(pane)
      leaveHome = registerFocusHome({
        root: () => pane,
        refocus: () => {
          pane.focus()
        },
      })
    })
    afterEach(() => {
      leaveHome()
      pane.remove()
    })
    const escapeFrom = (element: Element | null): void => {
      element?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))
      flushSync()
    }

    it('to the pane on Escape, however the list was opened', async () => {
      await openWith([unsent])
      escapeFrom(document.activeElement)
      await settle()
      expect(document.activeElement).toBe(pane)
      target.querySelector('button')?.click()
      flushSync()
      await settle()
      expect(pane.contains(document.activeElement)).toBe(false)
      escapeFrom(document.activeElement)
      await settle()
      expect(document.activeElement).toBe(pane)
    })

    it('to the file’s row after a question that came from it', async () => {
      show(RemoteEditDialogs)
      await openWith([unsent, conflict])
      buttonNamed('Choose what to do').click()
      flushSync()
      await settle()
      expect(remoteEditState.listOpen).toBe(false)
      escapeFrom(target.querySelector('.modal-overlay'))
      await settle()
      expect(remoteEditState.listOpen).toBe(true)
      expect(document.activeElement?.closest('[data-edit-row]')?.getAttribute('data-edit-row')).toBe('c')
    })

    it('to the pane after a question that came from elsewhere, or whose file is gone', async () => {
      show(RemoteEditDialogs)
      list([conflict])
      remoteEditState.dialog = { kind: 'conflict', sessionId: 'c' }
      flushSync()
      await settle()
      escapeFrom(target.querySelector('.modal-overlay'))
      await settle()
      expect(document.activeElement).toBe(pane)

      show(RemoteEditIndicator)
      openRemoteEditList()
      flushSync()
      buttonNamed('Choose what to do').click()
      flushSync()
      await settle()
      list([])
      await settle()
      expect(document.activeElement).toBe(pane)
    })
  })

  it('says why a file is on manual when Cmdr did it', async () => {
    const manual = { ...unsent, autoUpload: false }
    await openWith([manual])
    expect(target.textContent).not.toContain('stopped sending them by itself')
    list([{ ...manual, turnedManual: true }])
    expect(target.textContent).toContain('Your saves come faster than they can upload')
  })

  it('closes on Escape', async () => {
    await openWith([unsent])
    buttonNamed('Show in pane').dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }),
    )
    flushSync()
    expect(remoteEditState.listOpen).toBe(false)
  })

  it('has no a11y violations with a file in every state', async () => {
    await openWith(editFixtures(Date.now()))
    await expectNoA11yViolations(target)
  })
})

/** Return, on whatever the dialog left focused. */
function pressReturn(): void {
  const from = target.contains(document.activeElement) ? document.activeElement : target.querySelector('.modal-overlay')
  from?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))
}

describe('the conflict dialog', () => {
  const props = (state: string) => ({
    ...conflictFixtures[state],
    onAnswer: vi.fn(),
    onCompare: vi.fn(),
    onLater: vi.fn(),
  })

  it('offers the safest answer first', () => {
    show(ConflictDialog, props('edit'))
    const answers = [...target.querySelectorAll<HTMLElement>('[data-answer]')].map((one) => one.dataset.answer)
    expect(answers).toEqual(['saveMineAsCopy', 'replaceServers', 'useServers'])
  })

  it('offers what a put-back can take', () => {
    show(ConflictDialog, props('put-back'))
    const answers = [...target.querySelectorAll<HTMLElement>('[data-answer]')].map((one) => one.dataset.answer)
    expect(answers).toEqual(['dropPutBack', 'replaceServers', 'useServers'])
  })

  it('answers nothing on Return, and later on Escape', async () => {
    const handlers = props('edit')
    show(ConflictDialog, handlers)
    await settle()
    pressReturn()
    expect(handlers.onAnswer).not.toHaveBeenCalled()
    target
      .querySelector('.modal-overlay')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
    expect(handlers.onLater).toHaveBeenCalledOnce()
  })
})

describe('the stop dialog', () => {
  const props = (state: string) => ({
    ...stopEditFixtures[state],
    onUpload: vi.fn(),
    onTrash: vi.fn(),
    onResolve: vi.fn(),
    onKeep: vi.fn(),
  })

  it.each([
    ['unsent', 'onUpload'],
    ['waiting', 'onUpload'],
    ['unrecognized', 'onUpload'],
    ['refused', 'onUpload'],
    ['conflict', 'onResolve'],
  ] as const)('%s: Return runs %s, never the trash', async (state, handler) => {
    const handlers = props(state)
    show(StopEditDialog, handlers)
    await settle()
    pressReturn()
    expect(handlers[handler]).toHaveBeenCalledOnce()
    expect(handlers.onTrash).not.toHaveBeenCalled()
  })
})

describe('the put-back dialog', () => {
  const props = (state: string) => ({
    ...putBackFixtures[state],
    onConfirm: vi.fn(),
    onTryAgain: vi.fn(),
    onClose: vi.fn(),
  })

  it.each(['ask', 'changed'])('%s: Return puts nothing back', async (state) => {
    const handlers = props(state)
    show(PutBackDialog, handlers)
    await settle()
    pressReturn()
    expect(handlers.onConfirm).not.toHaveBeenCalled()
  })

  it('can’t be confirmed before the look is done', () => {
    show(PutBackDialog, props('checking'))
    expect(buttonNamed('Put back the original').disabled).toBe(true)
  })

  it('confirms the very check it shows', () => {
    const handlers = props('changed')
    show(PutBackDialog, handlers)
    buttonNamed('Replace it anyway').click()
    expect(handlers.onConfirm).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ checkId: 'gallery-check', changed: expect.anything() as unknown }),
    )
  })

  it('says where unsent changes go', () => {
    show(PutBackDialog, props('unsent-in-list'))
    expect(target.textContent).toContain('go to the Trash')
    target.replaceChildren()
    show(PutBackDialog, props('unsent-in-log'))
    expect(target.textContent).toContain('stay in your copy')
  })
})

describe('no a11y violations', () => {
  const nothing = (): void => {}
  it.each(Object.keys(conflictFixtures))('conflict: %s', async (state) => {
    show(ConflictDialog, { ...conflictFixtures[state], onAnswer: nothing, onCompare: nothing, onLater: nothing })
    await expectNoA11yViolations(target)
  })
  it.each(Object.keys(stopEditFixtures))('stop: %s', async (state) => {
    show(StopEditDialog, {
      ...stopEditFixtures[state],
      onUpload: nothing,
      onTrash: nothing,
      onResolve: nothing,
      onKeep: nothing,
    })
    await expectNoA11yViolations(target)
  })
  it.each(Object.keys(putBackFixtures))('put back: %s', async (state) => {
    show(PutBackDialog, { ...putBackFixtures[state], onConfirm: nothing, onTryAgain: nothing, onClose: nothing })
    await expectNoA11yViolations(target)
  })
  it('a row on its own, and a list of one', async () => {
    const [edit] = editFixtures(0)
    show(RemoteEditRow, { edit })
    await expectNoA11yViolations(target)
    target.replaceChildren()
    show(RemoteEditList, { edits: [edit], focus: null })
    await expectNoA11yViolations(target)
  })
  it('the dialog host, over the file the question is about', async () => {
    show(RemoteEditDialogs)
    const conflict = editFixtures(0).filter((edit) => edit.sessionId === 'conflict')
    list(conflict)
    remoteEditState.dialog = { kind: 'stop', sessionId: 'conflict' }
    flushSync()
    await settle()
    // Stop leads on to the conflict's own question, for the same file.
    buttonNamed('Choose what to do').click()
    flushSync()
    expect(target.querySelector('[data-answer="saveMineAsCopy"]')).not.toBeNull()
    await expectNoA11yViolations(target)
  })
  it('the toasts', async () => {
    show(OpeningManyToastContent, { toastId: 'c' })
    show(OpeningToastContent, { toastId: 'a', edit: editFixtures(0)[0] })
    show(RemoteEditToastContent, { toastId: 'b', message: 'Stopped.', actions: [{ label: 'Show', run: nothing }] })
    await expectNoA11yViolations(target)
  })
})
