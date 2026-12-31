/**
 * `DeleteDialog.svelte`: a count that stopped because the server was away starts again by itself
 * once the server is back, and only then.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { mount, tick, unmount } from 'svelte'
import DeleteDialog from './DeleteDialog.svelte'
import { summarizeDeleteItems } from './delete-dialog-utils'
import * as commands from '#lib/tauri-commands/index.js'
import type { ScanPreviewCompleteEvent, ScanPreviewErrorEvent } from '#lib/ipc/bindings.js'
import type { ConnectionState, VolumeInfo } from '#lib/file-explorer/types.js'

const share = vi.hoisted(() => ({ read: (): VolumeInfo[] => [] }))

vi.mock('#lib/stores/volume-store.svelte.js', () => ({ getVolumes: () => share.read() }))

vi.mock('#lib/tauri-commands/index.js', () => ({
  estimateOperationCost: vi.fn(() => Promise.resolve([])),
  notifyDialogOpened: vi.fn(() => Promise.resolve()),
  notifyDialogClosed: vi.fn(() => Promise.resolve()),
  checkHiddenLinks: vi.fn(() => Promise.resolve(null)),
  startScanPreview: vi.fn(),
  cancelScanPreview: vi.fn(() => Promise.resolve()),
  onScanPreviewProgress: vi.fn(() => Promise.resolve(() => {})),
  onScanPreviewComplete: vi.fn(),
  onScanPreviewError: vi.fn(),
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

let connection = $state<ConnectionState>('disconnected')
let mounted: ReturnType<typeof mount> | null = null
let onComplete: (event: ScanPreviewCompleteEvent) => void
let onError: (event: ScanPreviewErrorEvent) => void
const onConfirm = vi.fn()

async function flush(): Promise<void> {
  for (let i = 0; i < 15; i++) await tick()
}

async function setConnection(next: ConnectionState): Promise<void> {
  connection = next
  await flush()
}

async function mountDialog(): Promise<HTMLElement> {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mounted = mount(DeleteDialog, {
    target,
    props: {
      items: summarizeDeleteItems([{ name: 'photos', isDirectory: true, isSymlink: false }]),
      sourcePaths: ['/photos'],
      sourceFolderPath: '/',
      isPermanent: true,
      supportsTrash: false,
      isFromCursor: true,
      sourceVolumeId: 'testshare',
      onConfirm,
      onCancel: vi.fn(),
    },
  })
  await flush()
  return target
}

const stoppedLine = (target: HTMLElement) => target.querySelector('[data-test="delete-count-stopped"]')
const walks = () => vi.mocked(commands.startScanPreview).mock.calls
/** The backend's answer while no session serves the share. */
const away = { refusal: { type: 'source_not_connected', volumeId: 'testshare' } } as const

beforeEach(() => {
  vi.clearAllMocks()
  connection = 'disconnected'
  share.read = () => [{ id: 'testshare', path: '/testshare', connectionState: connection } as VolumeInfo]
  vi.mocked(commands.startScanPreview).mockImplementation((previewId) => Promise.resolve({ previewId }))
  vi.mocked(commands.onScanPreviewComplete).mockImplementation((handler) => {
    onComplete = handler
    return Promise.resolve(() => {})
  })
  vi.mocked(commands.onScanPreviewError).mockImplementation((handler) => {
    onError = handler
    return Promise.resolve(() => {})
  })
})

afterEach(() => {
  if (mounted) void unmount(mounted)
  mounted = null
  document.body.innerHTML = ''
})

describe('DeleteDialog once its server is back', () => {
  it('counts the same items again, and deletes from the new walk', async () => {
    vi.mocked(commands.startScanPreview).mockResolvedValueOnce(away)
    const target = await mountDialog()
    expect(stoppedLine(target)).not.toBeNull()

    await setConnection('direct')

    expect(walks()).toHaveLength(2)
    expect(walks()[1][1]).toEqual(walks()[0][1])
    expect(stoppedLine(target)).toBeNull()

    const previewId = walks()[1][0]
    onComplete({ previewId, filesTotal: 7, dirsTotal: 2, bytesTotal: 700 } as ScanPreviewCompleteEvent)
    await flush()
    expect(target.querySelector('.scan-stats')?.textContent).toContain('7')

    target.querySelector<HTMLButtonElement>('button.btn-danger')?.click()
    await flush()
    expect(onConfirm).toHaveBeenCalledWith(previewId, true, undefined)
  })

  it('counts again when the server left and came back in the middle of the count', async () => {
    connection = 'direct'
    await mountDialog()
    await setConnection('disconnected')
    await setConnection('direct')
    expect(walks()).toHaveLength(1)

    onError({ previewId: walks()[0][0], message: 'x', timedOut: true })
    await flush()

    expect(walks()).toHaveLength(2)
    expect(commands.cancelScanPreview).toHaveBeenCalledWith(walks()[0][0])
  })

  it('leaves a count that stopped while the server answered, and one that stops again', async () => {
    connection = 'direct'
    const target = await mountDialog()
    onError({ previewId: walks()[0][0], message: 'x', timedOut: false })
    await flush()
    expect(walks()).toHaveLength(1)

    await setConnection('disconnected')
    await setConnection('direct')
    expect(walks()).toHaveLength(2)
    onError({ previewId: walks()[1][0], message: 'x', timedOut: false })
    await flush()

    expect(walks()).toHaveLength(2)
    expect(stoppedLine(target)).not.toBeNull()
  })

  it('starts no new count under a confirm that is on its way', async () => {
    vi.mocked(commands.startScanPreview).mockResolvedValueOnce(away)
    const target = await mountDialog()
    target.querySelector<HTMLButtonElement>('button.btn-danger')?.click()
    await setConnection('direct')

    expect(onConfirm).toHaveBeenCalledTimes(1)
    expect(walks()).toHaveLength(1)
  })

  it('asks again whether folders are links, and drops a warning that no longer holds', async () => {
    vi.mocked(commands.startScanPreview).mockResolvedValueOnce(away)
    vi.mocked(commands.checkHiddenLinks).mockResolvedValueOnce({
      type: 'folders_may_be_links',
      path: '/testshare/photos',
      volumeId: 'testshare',
      share: 'testshare',
      why: 'notReachable',
    })
    const target = await mountDialog()
    expect(target.querySelector('[data-test="delete-hidden-links-warning"]')).not.toBeNull()

    await setConnection('direct')

    expect(commands.checkHiddenLinks).toHaveBeenCalledTimes(2)
    expect(target.querySelector('[data-test="delete-hidden-links-warning"]')).toBeNull()
  })
})
