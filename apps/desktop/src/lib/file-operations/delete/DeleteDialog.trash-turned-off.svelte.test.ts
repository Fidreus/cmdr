/**
 * `DeleteDialog.svelte` with the trash turned off in Settings (`fileOperations.useTrash`):
 * F8 opens it as a permanent delete, and the dialog has to make that unmistakable,
 * since the person pressed the key that usually trashes.
 */

import { summarizeDeleteItems } from './delete-dialog-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { mount, tick } from 'svelte'
import DeleteDialog from './DeleteDialog.svelte'

vi.mock('#lib/tauri-commands/index.js', () => ({
  estimateOperationCost: vi.fn(() => Promise.resolve([])),
  notifyDialogOpened: vi.fn(() => Promise.resolve()),
  notifyDialogClosed: vi.fn(() => Promise.resolve()),
  startScanPreview: vi.fn(() => Promise.resolve({ previewId: 'preview-1' })),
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

const ITEMS = [{ name: 'notes.txt', isDirectory: false, isSymlink: false, size: 12 }]

function mountDialog(options: { trashTurnedOff: boolean; supportsTrash?: boolean }) {
  const target = document.createElement('div')
  document.body.appendChild(target)
  const confirms: boolean[] = []
  mount(DeleteDialog, {
    target,
    props: {
      items: summarizeDeleteItems(ITEMS),
      sourcePaths: ['/Users/test/notes.txt'],
      sourceFolderPath: '/Users/test',
      isPermanent: true,
      supportsTrash: options.supportsTrash ?? true,
      trashTurnedOff: options.trashTurnedOff,
      isFromCursor: true,
      sourceVolumeId: 'root',
      onConfirm: (_previewId: string | null, isPermanent: boolean) => confirms.push(isPermanent),
      onConfirmInBackground: () => {},
      onCancel: () => {},
    },
  })
  return { target, confirms }
}

function bannerText(target: HTMLElement): string {
  return target.querySelector('#delete-warning-text')?.textContent?.replace(/\s+/g, ' ').trim() ?? ''
}

describe('DeleteDialog with the trash turned off', () => {
  beforeEach(() => {
    document.body.innerHTML = ''
  })

  afterEach(() => {
    vi.clearAllMocks()
  })

  it('says the trash is off in Settings and that the delete is permanent', async () => {
    const { target } = mountDialog({ trashTurnedOff: true })
    await tick()

    expect(bannerText(target)).toContain('The trash is turned off in Settings.')
    expect(bannerText(target)).toContain('permanently deleted')
    expect(target.querySelector('[role="alertdialog"]')).not.toBeNull()
    expect(target.querySelector('[role="alertdialog"]')?.getAttribute('aria-describedby')).toBe('delete-warning-text')
  })

  it('offers no way back to the trash: no switch, and no background start', async () => {
    const { target } = mountDialog({ trashTurnedOff: true })
    await tick()

    expect(target.querySelector('[role="switch"]')).toBeNull()
    expect(target.textContent).not.toContain('Move to trash')
    expect(target.querySelector('[aria-keyshortcuts="F2"]')).toBeNull()
  })

  it('keeps the volume’s own banner where the volume has no trash anyway', async () => {
    const { target } = mountDialog({ trashTurnedOff: true, supportsTrash: false })
    await tick()

    expect(bannerText(target)).toContain('This volume doesn’t support trash.')
    expect(bannerText(target)).not.toContain('turned off in Settings')
  })

  it('shows no such banner while the trash is in use', async () => {
    const { target } = mountDialog({ trashTurnedOff: false })
    await tick()

    expect(bannerText(target)).not.toContain('turned off in Settings')
  })
})
