/**
 * `DeleteDialog.svelte`: a delete inside a signed app or code package (`.jar`, `.apk`, …) adds
 * one sentence to the archive banner, saying the package loses its signature. Cmdr still deletes.
 */

import { afterEach, describe, expect, it, vi } from 'vitest'
import { mount, tick } from 'svelte'
import DeleteDialog from './DeleteDialog.svelte'
import { summarizeDeleteItems } from './delete-dialog-utils'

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

const SIGNED_NOTE = 'Changing a signed package removes its signature'

async function bannerText(folder: string): Promise<string> {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mount(DeleteDialog, {
    target,
    props: {
      items: summarizeDeleteItems([{ name: 'icon.png', isDirectory: false, isSymlink: false, size: 12 }]),
      sourcePaths: [`${folder}/icon.png`],
      sourceFolderPath: folder,
      isPermanent: true,
      supportsTrash: false,
      isArchive: true,
      isFromCursor: true,
      sourceVolumeId: 'root',
      onConfirm: () => {},
      onCancel: () => {},
    },
  })
  await tick()
  return document.getElementById('delete-warning-text')?.textContent ?? ''
}

afterEach(() => {
  document.body.innerHTML = ''
})

describe('DeleteDialog inside a signed package', () => {
  it('says the package loses its signature', async () => {
    expect(await bannerText('/Users/test/app.apk/res')).toContain(SIGNED_NOTE)
  })

  it('keeps the plain archive banner for a zip', async () => {
    const text = await bannerText('/Users/test/photos.zip/2024')
    expect(text).toContain('removed from the zip for good')
    expect(text).not.toContain(SIGNED_NOTE)
  })
})
