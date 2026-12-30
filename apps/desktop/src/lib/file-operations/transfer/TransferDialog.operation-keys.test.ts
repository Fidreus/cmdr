/**
 * The copy, move, and compress keys inside the open dialog (#2505): the active operation's key
 * steps the destination box's selection, another's switches to it, and the ones pressed before the
 * dialog was up run in order once it is.
 */

import { describe, it, expect, vi, afterEach } from 'vitest'
import { tick } from 'svelte'
import {
  deferred,
  flushMicrotasks,
  freeArchivePathMock,
  getHomeFolderMock,
  mountDialog,
  pathInput,
  settleExistsCheck,
  startScanPreviewMock,
  type ConfirmFn,
} from './test-transfer-dialog-harness'
import { runMenuClaim } from '#lib/commands/menu-claims.js'
import { resetShortcut, setShortcut } from '#lib/shortcuts/index.js'

const ONE_FILE = { sourcePaths: ['/Users/test/report.pdf'], fileCount: 1, folderCount: 0 }

afterEach(() => {
  resetShortcut('file.copy')
})

async function open(opts: Parameters<typeof mountDialog>[0] = {}): Promise<HTMLElement> {
  const target = mountDialog({ ...ONE_FILE, ...opts })
  await flushMicrotasks()
  return target
}

async function press(on: Element, key: string, init: KeyboardEventInit = {}): Promise<KeyboardEvent> {
  const event = new KeyboardEvent('keydown', { key, code: key, bubbles: true, cancelable: true, ...init })
  on.dispatchEvent(event)
  await tick()
  return event
}

function selection(target: HTMLElement): string {
  const input = pathInput(target)
  return input.value.slice(input.selectionStart ?? 0, input.selectionEnd ?? 0)
}

function operation(target: HTMLElement): string | undefined {
  return target.querySelector('.tg-item[data-state="on"]')?.textContent.trim()
}

function retype(target: HTMLElement, text: string): void {
  const input = pathInput(target)
  input.value = text
  input.dispatchEvent(new Event('input', { bubbles: true }))
}

/** The compress block's slide, or its teardown lands after the test. */
const slid = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 400))

describe('the active operation’s key', () => {
  it('steps from the whole path to the name, the name with its extension, and round', async () => {
    const target = await open()
    const input = pathInput(target)
    expect(selection(target)).toBe('/Users/test/dest/report.pdf')
    const event = await press(input, 'F5')
    expect(event.defaultPrevented).toBe(true)
    expect(selection(target)).toBe('report')
    await press(input, 'F5')
    expect(selection(target)).toBe('report.pdf')
    await press(input, 'F5')
    expect(selection(target)).toBe('/Users/test/dest/report.pdf')
  })

  it('selects the name in the text as it is now', async () => {
    const target = await open()
    retype(target, '/Users/test/other/draft.md')
    await tick()
    pathInput(target).setSelectionRange(4, 4)
    await press(pathInput(target), 'F5')
    expect(selection(target)).toBe('draft')
  })

  it('takes focus back to the box from elsewhere in the dialog', async () => {
    const target = await open()
    const button = target.querySelector<HTMLButtonElement>('.btn-primary')
    button?.focus()
    await press(button as HTMLButtonElement, 'F5')
    expect(document.activeElement).toBe(pathInput(target))
    expect(selection(target)).toBe('report')
  })

  it('steps between the path and the folder’s name for several items', async () => {
    const target = await open({ sourcePaths: ['/Users/test/a', '/Users/test/b'], fileCount: 2 })
    await press(pathInput(target), 'F5')
    expect(selection(target)).toBe('dest')
    await press(pathInput(target), 'F5')
    expect(selection(target)).toBe('/Users/test/dest')
  })

  it('follows a rebound key, and leaves the old one alone', async () => {
    setShortcut('file.copy', 0, 'F9')
    const target = await open()
    await press(pathInput(target), 'F5')
    expect(selection(target)).toBe('/Users/test/dest/report.pdf')
    await press(pathInput(target), 'F9')
    expect(selection(target)).toBe('report')
  })

  it('leaves a text-editing key to the box, whatever it is bound to', async () => {
    setShortcut('file.copy', 0, 'Ctrl+C') // The test platform is Linux.
    const target = await open()
    const event = await press(pathInput(target), 'c', { ctrlKey: true, code: 'KeyC' })
    expect(event.defaultPrevented).toBe(false)
    expect(selection(target)).toBe('/Users/test/dest/report.pdf')
    expect(runMenuClaim('file.copy')).toBe(false)
  })

  it('answers the native menu’s accelerator, once per press', async () => {
    const target = await open()
    await press(pathInput(target), 'F5')
    expect(runMenuClaim('file.copy')).toBe(true) // The same press's other half.
    expect(selection(target)).toBe('report')
    expect(runMenuClaim('file.move')).toBe(true)
    await tick()
    expect(operation(target)).toBe('Move')
  })
})

describe('another operation’s key', () => {
  it('switches between copy and move, keeping the text and the selection', async () => {
    const target = await open({ sourcePaths: ['/Users/test/a', '/Users/test/b'], fileCount: 2 })
    const input = pathInput(target)
    retype(target, '/Users/test/else/')
    await tick()
    input.setSelectionRange(3, 7)
    await press(input, 'F6')
    expect(operation(target)).toBe('Move')
    expect(input.value).toBe('/Users/test/else/')
    expect([input.selectionStart, input.selectionEnd]).toEqual([3, 7])
    expect(document.activeElement).toBe(input)
    await press(input, 'F5')
    expect(operation(target)).toBe('Copy')
  })

  it('selects the archive’s name on Compress, through the free name’s arrival, and the file’s on the way back', async () => {
    const free = deferred<string | null>()
    freeArchivePathMock.mockReturnValue(free.promise)
    const target = await open()
    await press(pathInput(target), 'F5', { altKey: true })
    expect(operation(target)).toBe('Compress')
    expect(selection(target)).toBe('report.pdf')
    await slid()
    free.resolve('/Users/test/dest/report.pdf (1).zip')
    await flushMicrotasks()
    expect(selection(target)).toBe('report.pdf (1)')
    await press(pathInput(target), 'F5', { altKey: true })
    expect(selection(target)).toBe('report.pdf (1).zip')
    await press(pathInput(target), 'F6')
    expect(operation(target)).toBe('Move')
    expect(selection(target)).toBe('report')
    await slid()
  })

  it('does nothing in rename mode, where the move key steps', async () => {
    const target = await open({ operationType: 'move', newName: 'new.pdf' })
    const input = pathInput(target)
    const whole = input.value
    expect((await press(input, 'F5')).defaultPrevented).toBe(true)
    expect((await press(input, 'F5', { altKey: true })).defaultPrevented).toBe(true)
    expect(selection(target)).toBe(whole)
    await press(input, 'F6')
    expect(selection(target)).toBe('new')
  })

  it('changes nothing once a confirm is on its way', async () => {
    const start = deferred<{ previewId: string }>()
    startScanPreviewMock.mockReturnValue(start.promise)
    const onConfirm = vi.fn<ConfirmFn>()
    const target = await open({ onConfirm })
    await press(pathInput(target), 'Enter')
    await press(pathInput(target), 'F6')
    start.resolve({ previewId: 'preview-1' })
    await flushMicrotasks()
    expect(onConfirm).toHaveBeenCalledTimes(1)
    expect(onConfirm.mock.calls[0][0].operationType).toBe('copy')
  })
})

describe('keys pressed before the dialog was ready', () => {
  it('F5, F5 opens with the name selected', async () => {
    const target = await open({ queuedOperations: ['copy'] })
    expect(selection(target)).toBe('report')
  })

  it('F5, F6 opens on Move, with one scan', async () => {
    const target = await open({ queuedOperations: ['move'] })
    expect(operation(target)).toBe('Move')
    expect(startScanPreviewMock).toHaveBeenCalledTimes(1)
  })

  it('starts one scan when the switch leaves a rename in place', async () => {
    const phone = 'mtp-336592896:65538'
    await open({ operationType: 'move', sourceVolumeId: phone, currentVolumeId: phone, queuedOperations: ['copy'] })
    expect(startScanPreviewMock).toHaveBeenCalledTimes(1)
  })

  it('F5, F6, Enter moves', async () => {
    const onConfirm = vi.fn<ConfirmFn>()
    mountDialog({ ...ONE_FILE, onConfirm, queuedOperations: ['move'], queuedKey: 'Enter' })
    await settleExistsCheck()
    await flushMicrotasks()
    expect(onConfirm).toHaveBeenCalledTimes(1)
    expect(onConfirm.mock.calls[0][0].operationType).toBe('move')
  })

  it('ignores a key after the queued Enter', async () => {
    const onConfirm = vi.fn<ConfirmFn>()
    const target = await open({ onConfirm, queuedKey: 'Enter' })
    await press(pathInput(target), 'F6')
    await settleExistsCheck()
    await flushMicrotasks()
    expect(onConfirm.mock.calls[0][0].operationType).toBe('copy')
  })

  it('keeps a key and an Enter pressed in the dialog while it still resolves the home folder', async () => {
    const home = deferred<string>()
    getHomeFolderMock.mockReturnValueOnce(home.promise)
    const onConfirm = vi.fn<ConfirmFn>()
    const target = mountDialog({ ...ONE_FILE, onConfirm })
    await tick()
    await press(pathInput(target), 'F6')
    await press(pathInput(target), 'Enter')
    home.resolve('/Users/test')
    await flushMicrotasks()
    expect(onConfirm).toHaveBeenCalledTimes(1)
    expect(onConfirm.mock.calls[0][0].operationType).toBe('move')
  })
})

describe('the toggle', () => {
  it('names each operation’s key for a screen reader', async () => {
    const target = await open()
    const keys = [...target.querySelectorAll('.tg-root .tg-item')].map((cell) => cell.getAttribute('aria-keyshortcuts'))
    expect(keys.slice(0, 3)).toEqual(['F5', 'F6', 'Alt+F5'])
  })
})

describe('in a place that nothing can be taken away from', () => {
  const inTheImage = { sourcePaths: ['/Users/test/app.dmg/a.txt'], sourceFolderPath: '/Users/test/app.dmg' }
  const cell = (target: HTMLElement, label: string) =>
    [...target.querySelectorAll<HTMLButtonElement>('.tg-item')].find((item) => item.textContent.trim() === label)

  it('grays out Move and says why, also to a screen reader', async () => {
    const target = await open(inTheImage)
    const reason = 'Cmdr can’t change what’s in a disk image. You can copy files from it.'
    expect(cell(target, 'Move')?.disabled).toBe(true)
    expect(cell(target, 'Move')?.getAttribute('aria-label')).toBe(`Move: ${reason}`)
    expect(cell(target, 'Copy')?.disabled).toBe(false)
    expect(cell(target, 'Compress')?.disabled).toBe(false)

    // Its key doesn't pick it either.
    await press(pathInput(target), 'F6')
    expect(operation(target)).toBe('Copy')
  })

  it('leaves Move there in a zip, which gives its files away', async () => {
    const target = await open({ sourcePaths: ['/Users/test/a.zip/a.txt'], sourceFolderPath: '/Users/test/a.zip' })
    expect(cell(target, 'Move')?.disabled).toBe(false)
    expect(cell(target, 'Move')?.hasAttribute('aria-label')).toBe(false)
  })
})
