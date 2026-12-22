/**
 * `DeleteDialog.svelte` with the trash turned off in Settings (`fileOperations.useTrash`):
 * F8 opens it as a permanent delete, and the dialog has to make that unmistakable,
 * since the person pressed the key that usually trashes. It says so in the same
 * banner every other permanent delete gets, Undo included.
 */

import { summarizeDeleteItems } from './delete-dialog-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { mount, tick } from 'svelte'
import DeleteDialog from './DeleteDialog.svelte'
import type { ScanPreviewProgressEvent } from '#lib/ipc/bindings.js'
import { pinMintedIds, unpinMintedIds } from '../test-minted-ids'

/** The mounted dialog's scan listener, so a test can drive the walk. */
let reportProgress: ((event: ScanPreviewProgressEvent) => void) | undefined

vi.mock('#lib/tauri-commands/index.js', () => ({
  estimateOperationCost: vi.fn(() => Promise.resolve([])),
  notifyDialogOpened: vi.fn(() => Promise.resolve()),
  notifyDialogClosed: vi.fn(() => Promise.resolve()),
  startScanPreview: vi.fn(() => Promise.resolve({ previewId: 'preview-1' })),
  cancelScanPreview: vi.fn(() => Promise.resolve()),
  onScanPreviewProgress: vi.fn((handler: (event: ScanPreviewProgressEvent) => void) => {
    reportProgress = handler
    return Promise.resolve(() => {})
  }),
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

function mountDialog(options: { trashTurnedOff: boolean; supportsTrash?: boolean; cloudOnlineOnly?: 'all' | 'mixed' }) {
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
      cloudOnlineOnly: options.cloudOnlineOnly ?? null,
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
  return target.querySelector('#delete-warning-text')?.textContent.replace(/\s+/g, ' ').trim() ?? ''
}

describe('DeleteDialog with the trash turned off', () => {
  beforeEach(() => {
    document.body.innerHTML = ''
    pinMintedIds('preview-1')
  })

  afterEach(() => {
    vi.clearAllMocks()
    unpinMintedIds()
  })

  it('warns that the trash is off, that the delete is permanent, and that Undo can’t help', async () => {
    const { target } = mountDialog({ trashTurnedOff: true })
    await tick()

    expect(bannerText(target)).toBe(
      'The trash is turned off in Settings. This delete is permanent: you can’t undo it or get the files back.',
    )
    const dialog = target.querySelector('[role="alertdialog"]')
    expect(dialog).not.toBeNull()
    expect(dialog?.getAttribute('aria-describedby')).toBe('delete-warning-text')
  })

  it('says it in the same warning banner as every other permanent delete, above the file list', async () => {
    const { target } = mountDialog({ trashTurnedOff: true })
    await tick()

    const banner = target.querySelector('.warning-banner')
    expect(banner?.getAttribute('role')).toBe('alert')
    expect(banner?.parentElement?.firstElementChild).toBe(banner)
  })

  it('keeps its own warning for online-only files, whose banner would offer a way back to the trash', async () => {
    const { target } = mountDialog({ trashTurnedOff: true, supportsTrash: false, cloudOnlineOnly: 'mixed' })
    await tick()

    expect(bannerText(target)).toContain('turned off in Settings')
    expect(bannerText(target)).not.toContain('available offline')
  })

  it('keeps its own warning when the walk finds an online-only file', async () => {
    const { target } = mountDialog({ trashTurnedOff: true })
    for (let i = 0; i < 6; i++) await tick()
    reportProgress?.({ previewId: 'preview-1', onlineOnlyFound: true } as ScanPreviewProgressEvent)
    await tick()

    expect(bannerText(target)).toContain('turned off in Settings')
    expect(bannerText(target)).not.toContain('available offline')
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

  it('shows no such warning while the trash is in use', async () => {
    const { target } = mountDialog({ trashTurnedOff: false })
    await tick()

    expect(bannerText(target)).not.toContain('turned off in Settings')
  })
})
