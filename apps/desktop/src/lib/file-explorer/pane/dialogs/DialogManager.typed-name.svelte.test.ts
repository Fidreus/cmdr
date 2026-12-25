/**
 * A name typed while New folder or New file waited (`pending-press-keys.ts`) lands in the field as
 * if typed over the selected pre-fill, and the field has focus before the next key can arrive.
 */

import { afterEach, describe, expect, it, vi } from 'vitest'
import { flushSync, mount, unmount, type ComponentProps } from 'svelte'

vi.mock('#lib/tauri-commands/index.js', async (orig) => ({
  ...(await orig<typeof import('#lib/tauri-commands/index.js')>()),
  notifyDialogOpened: vi.fn(() => Promise.resolve()),
  notifyDialogClosed: vi.fn(() => Promise.resolve()),
  findFileIndex: vi.fn(() => Promise.resolve(null)),
  getAiStatus: vi.fn(() => Promise.resolve('unavailable')),
  getNameRules: vi.fn(() => Promise.reject(new Error('not in tests'))),
  onDirectoryDiff: vi.fn(() => Promise.resolve(() => {})),
}))

import DialogManager from './DialogManager.svelte'
import type { NewFolderDialogPropsData } from './dialog-props'

type DialogManagerProps = ComponentProps<typeof DialogManager>

let host: HTMLDivElement
let component: Record<string, unknown> | null = null

afterEach(() => {
  if (component) void unmount(component)
  component = null
  host.remove()
})

/** Opens the dialog and returns its field in the state the next keypress (a new task) would find. */
async function open(kind: 'folder' | 'file', typedName?: string): Promise<HTMLInputElement> {
  host = document.createElement('div')
  document.body.appendChild(host)
  const opening: NewFolderDialogPropsData = {
    pane: 'left',
    currentPath: '/Users/test_user_1',
    listingId: 'listing-1',
    showHiddenFiles: false,
    initialName: 'report',
    typedName,
    volumeId: 'root',
    initiator: 'user',
  }
  const props: Partial<DialogManagerProps> = {
    showNewFolderDialog: kind === 'folder',
    newFolderDialogProps: opening,
    showNewFileDialog: kind === 'file',
    newFileDialogProps: opening,
    registerNewFolderConfirmer: () => () => {},
    registerNewFileConfirmer: () => () => {},
  }
  const nextTask = new Promise((resolve) => setTimeout(resolve, 0))
  component = mount(DialogManager, { target: host, props: props as DialogManagerProps })
  await nextTask
  const field = host.querySelector('input')
  if (!field) throw new Error('name field missing')
  return field
}

describe.each(['folder', 'file'] as const)('the New %s dialog', (kind) => {
  it('opens on the typed name with the caret at its end, focused before the next key', async () => {
    const field = await open(kind, 'my trip')
    expect(document.activeElement).toBe(field)
    expect(field.value).toBe('my trip')
    expect([field.selectionStart, field.selectionEnd]).toEqual([7, 7])
  })

  it('opens empty when the typed name was erased', async () => {
    expect((await open(kind, '')).value).toBe('')
  })

  it('checks the typed name', async () => {
    await open(kind, 'a/b')
    flushSync()
    expect(host.querySelector('[role="alert"]')).not.toBeNull()
  })

  it('still selects an untouched pre-fill', async () => {
    const field = await open(kind)
    expect(document.activeElement).toBe(field)
    expect([field.selectionStart, field.selectionEnd]).toEqual([0, 'report'.length])
  })
})
