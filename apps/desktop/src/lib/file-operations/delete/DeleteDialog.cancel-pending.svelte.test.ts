/**
 * Backing out of a delete while its confirm waits for the scan preview to start (#1950).
 *
 * The start's IPC carries every source path, so at 200k files it takes seconds. Cancel, ×,
 * and Escape stay live meanwhile, and a confirm that wakes to a cancel deletes NOTHING: the
 * data-safety line. The preview is freed by the dialog's own id, before the start answers.
 */

import { summarizeDeleteItems } from './delete-dialog-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { mount, tick, unmount } from 'svelte'
import DeleteDialog from './DeleteDialog.svelte'
import * as commands from '#lib/tauri-commands/index.js'
import { pinMintedIds, unpinMintedIds } from '../test-minted-ids'

vi.mock('#lib/tauri-commands/index.js', () => ({
  estimateOperationCost: vi.fn(() => Promise.resolve([])),
  notifyDialogOpened: vi.fn(() => Promise.resolve()),
  notifyDialogClosed: vi.fn(() => Promise.resolve()),
  startScanPreview: vi.fn(),
  cancelScanPreview: vi.fn(() => Promise.resolve()),
  onScanPreviewProgress: vi.fn(() => Promise.resolve(() => {})),
  onScanPreviewComplete: vi.fn(() => Promise.resolve(() => {})),
  onScanPreviewError: vi.fn(() => Promise.resolve(() => {})),
  onScanPreviewCancelled: vi.fn(() => Promise.resolve(() => {})),
}))

vi.mock('#lib/settings/index.js', () => ({
  getSetting: vi.fn(() => 500),
}))

vi.mock('#lib/settings/reactive-settings.svelte.js', () => ({
  formatFileSize: vi.fn((n: number | undefined) => (n === undefined ? '' : `${String(n)} B`)),
  getFileSizeFormat: vi.fn(() => 'binary'),
  getFileSizeUnit: vi.fn(() => 'bytes'),
}))

const FOLDER = '/Users/me/Documents'

let target: HTMLElement
let dialog: ReturnType<typeof mount> | null = null
let resolveStart: (value: { previewId: string }) => void = () => {}

beforeEach(() => {
  pinMintedIds('preview-1')
  vi.mocked(commands.cancelScanPreview).mockClear()
  vi.mocked(commands.startScanPreview).mockReset()
  vi.mocked(commands.startScanPreview).mockReturnValue(
    new Promise((resolve) => {
      resolveStart = resolve
    }),
  )
})

afterEach(() => {
  if (dialog) void unmount(dialog)
  dialog = null
  target.remove()
  unpinMintedIds()
})

function mountDialog(onConfirm: () => void, onCancel: () => void): HTMLElement {
  target = document.createElement('div')
  document.body.appendChild(target)
  dialog = mount(DeleteDialog, {
    target,
    props: {
      items: summarizeDeleteItems([{ name: 'notes.txt', isDirectory: false, isSymlink: false, size: 12 }]),
      sourcePaths: [`${FOLDER}/notes.txt`],
      sourceFolderPath: FOLDER,
      isPermanent: true,
      supportsTrash: false,
      isFromCursor: true,
      sourceVolumeId: 'root',
      onConfirm,
      onCancel,
    },
  })
  return target
}

async function flushMicrotasks(): Promise<void> {
  for (let i = 0; i < 8; i++) {
    await Promise.resolve()
    await tick()
  }
}

function dialogElement(): HTMLElement {
  return target.querySelector<HTMLElement>('[role="dialog"], [role="alertdialog"]') ?? target
}

function pressKey(key: string): void {
  dialogElement().dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }))
}

describe('DeleteDialog backed out of while a confirm is pending', () => {
  it.each([
    [
      'the Cancel button',
      () => {
        Array.from(target.querySelectorAll<HTMLButtonElement>('button'))
          .find((b) => b.textContent.trim() === 'Cancel')
          ?.click()
      },
    ],
    [
      'the ×',
      () => {
        target.querySelector<HTMLButtonElement>('.modal-close-button')?.click()
      },
    ],
    [
      'Escape',
      () => {
        pressKey('Escape')
      },
    ],
  ])('%s closes, frees the preview, and deletes nothing', async (_route, backOut) => {
    const onConfirm = vi.fn()
    const onCancel = vi.fn()
    mountDialog(onConfirm, onCancel)
    await flushMicrotasks()

    pressKey('Enter')
    await flushMicrotasks()
    expect(onConfirm).not.toHaveBeenCalled()

    backOut()
    await flushMicrotasks()
    expect(onCancel).toHaveBeenCalledTimes(1)
    expect(commands.cancelScanPreview).toHaveBeenCalledWith('preview-1')

    resolveStart({ previewId: 'preview-1' })
    await flushMicrotasks()

    expect(onConfirm, 'a cancelled confirm never deletes').not.toHaveBeenCalled()
  })
})
