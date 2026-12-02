/**
 * The Compress dialog's zip / 7z choice. The archive format is the target's NAME SUFFIX
 * (there is no format argument across IPC): the toggle swaps a trailing `.zip` / `.7z` on
 * the path box's leaf, and a typed suffix flips the toggle. "Encrypt filenames" exists only
 * for a protected 7z and rides the confirm payload next to the password.
 */

import { describe, it, expect, vi } from 'vitest'
import { tick } from 'svelte'
import {
  confirmButton,
  clickToggle,
  flushMicrotasks,
  mountDialog,
  pathInput,
  settleExistsCheck,
  type ConfirmFn,
  openCompressOptions,
  settingOverrides,
  setSettingSpy,
} from './test-transfer-dialog-harness'

const SECRET = 'test-password-1'

async function mountCompress(onConfirm?: ConfirmFn): Promise<HTMLElement> {
  const target = mountDialog({ operationType: 'compress', onConfirm })
  await settleExistsCheck()
  await flushMicrotasks()
  await openCompressOptions(target)
  return target
}

function formatItems(target: HTMLElement): HTMLButtonElement[] {
  return Array.from(target.querySelectorAll<HTMLButtonElement>('.compress-extras .tg-item'))
}

function selectedFormat(target: HTMLElement): string | undefined {
  return formatItems(target)
    .find((item) => item.getAttribute('data-state') === 'on')
    ?.textContent.trim()
}

async function pickFormat(target: HTMLElement, label: 'zip' | '7z'): Promise<void> {
  clickToggle(target, label)
  await flushMicrotasks()
}

async function typePath(target: HTMLElement, text: string): Promise<void> {
  const input = pathInput(target)
  input.value = text
  input.dispatchEvent(new Event('input', { bubbles: true }))
  await tick()
  await flushMicrotasks()
}

function checkboxes(target: HTMLElement): HTMLInputElement[] {
  return Array.from(target.querySelectorAll<HTMLInputElement>('.compress-encryption input[type="checkbox"]'))
}

async function tickProtect(target: HTMLElement): Promise<void> {
  checkboxes(target)[0].click()
  await flushMicrotasks()
}

function encryptFilenamesBox(target: HTMLElement): HTMLInputElement | undefined {
  return checkboxes(target)[1]
}

async function fillPasswords(target: HTMLElement): Promise<void> {
  for (const field of target.querySelectorAll<HTMLInputElement>('.compress-encryption input.text-field-control')) {
    field.value = SECRET
    field.dispatchEvent(new Event('input', { bubbles: true }))
  }
  await tick()
}

describe('TransferDialog: compress format', () => {
  it('defaults to zip, with the toggle above the level control and the operation toggle still first', async () => {
    const target = await mountCompress()

    expect(formatItems(target).map((item) => item.textContent.trim())).toEqual(['zip', '7z'])
    expect(selectedFormat(target)).toBe('zip')
    expect(pathInput(target).value.endsWith('.zip')).toBe(true)
    // The e2e suite reads the operation toggle as the FIRST `.tg-root .tg-item[data-state="on"]`.
    expect(target.querySelector('.tg-root .tg-item[data-state="on"]')?.textContent.trim()).toBe('Compress')
    const extras = target.querySelector('.compress-extras')
    const format = extras?.querySelector('.tg-root')
    const level = extras?.querySelector('.compress-level, [data-compress-level], input[type="range"]')
    if (format && level) {
      expect(format.compareDocumentPosition(level) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    }
  })

  it('swaps only the trailing suffix when the toggle changes, and back', async () => {
    const target = await mountCompress()
    await typePath(target, '/Users/test/my.zip.d/photos.zip')

    await pickFormat(target, '7z')
    expect(pathInput(target).value).toBe('/Users/test/my.zip.d/photos.7z')
    expect(selectedFormat(target)).toBe('7z')

    await pickFormat(target, 'zip')
    expect(pathInput(target).value).toBe('/Users/test/my.zip.d/photos.zip')
  })

  it('appends the suffix when the leaf has neither', async () => {
    const target = await mountCompress()
    await typePath(target, '/Users/test/photos.tar')

    await pickFormat(target, '7z')

    expect(pathInput(target).value).toBe('/Users/test/photos.tar.7z')
  })

  it('flips the toggle when a typed leaf ends in .7z or .zip, and leaves it for any other leaf', async () => {
    const target = await mountCompress()

    await typePath(target, '/Users/test/photos.7z')
    expect(selectedFormat(target)).toBe('7z')

    await typePath(target, '/Users/test/photos.tar')
    expect(selectedFormat(target)).toBe('7z')

    await typePath(target, '/Users/test/photos.ZIP')
    expect(selectedFormat(target)).toBe('zip')
  })

  it('keeps the format when leaving and returning to Compress', async () => {
    const target = await mountCompress()
    await pickFormat(target, '7z')

    clickToggle(target, 'Copy')
    await flushMicrotasks()
    await new Promise((resolve) => setTimeout(resolve, 600))
    const compress = Array.from(target.querySelectorAll<HTMLButtonElement>('.tg-root .tg-item')).find(
      (item) => item.textContent.trim() === 'Compress',
    )
    compress?.click()
    await flushMicrotasks()
    // Let the section's slide-in finish, or its teardown lands after the test.
    await new Promise((resolve) => setTimeout(resolve, 600))

    expect(pathInput(target).value.endsWith('.7z')).toBe(true)
    expect(selectedFormat(target)).toBe('7z')
  })

  it('keeps the estimate for a 7z, worded as an upper limit', async () => {
    const target = await mountCompress()
    const label = (): string | undefined =>
      target.querySelector('.compress-extras .estimate .estimate-label')?.textContent.trim()
    // Mid-scan with no estimate yet, the line shows its loading affordance.
    expect(label()).toBe('Estimated size')

    // The deflate figure is a 7z's ceiling (LZMA2 nearly always packs smaller): the line stays.
    await pickFormat(target, '7z')
    expect(label()).toBe('Estimated size, up to')

    await pickFormat(target, 'zip')
    expect(label()).toBe('Estimated size')
  })

  it('starts on the remembered format, and a pick is remembered for next time', async () => {
    settingOverrides.set('behavior.archiveCompressFormat', '7z')
    const target = await mountCompress()
    expect(selectedFormat(target)).toBe('7z')
    expect(pathInput(target).value.endsWith('.7z')).toBe(true)
    // Opening on the remembered format writes nothing.
    expect(setSettingSpy).not.toHaveBeenCalledWith('behavior.archiveCompressFormat', expect.anything())

    await pickFormat(target, 'zip')
    expect(setSettingSpy).toHaveBeenCalledWith('behavior.archiveCompressFormat', 'zip')
  })

  it('remembers a format the person typed as the suffix', async () => {
    const target = await mountCompress()
    await typePath(target, '/Users/test/photos.7z')
    expect(setSettingSpy).toHaveBeenCalledWith('behavior.archiveCompressFormat', '7z')
  })
})

describe('TransferDialog: encrypt filenames', () => {
  it('shows only for a 7z that is being protected', async () => {
    const target = await mountCompress()
    await tickProtect(target)
    expect(encryptFilenamesBox(target)).toBeUndefined()

    await pickFormat(target, '7z')
    expect(encryptFilenamesBox(target)).toBeDefined()
    expect(encryptFilenamesBox(target)?.checked).toBe(false)

    await tickProtect(target) // protect off
    expect(encryptFilenamesBox(target)).toBeUndefined()
  })

  it('clears when the protect box is unticked or the format returns to zip', async () => {
    const target = await mountCompress()
    await pickFormat(target, '7z')
    await tickProtect(target)
    encryptFilenamesBox(target)?.click()
    await flushMicrotasks()
    expect(encryptFilenamesBox(target)?.checked).toBe(true)

    await pickFormat(target, 'zip')
    await pickFormat(target, '7z')
    expect(encryptFilenamesBox(target)?.checked).toBe(false)

    encryptFilenamesBox(target)?.click()
    await flushMicrotasks()
    await tickProtect(target) // off
    await tickProtect(target) // on again
    expect(encryptFilenamesBox(target)?.checked).toBe(false)
  })

  it('rides the confirm payload only for a protected 7z', async () => {
    const onConfirm = vi.fn<ConfirmFn>()
    const target = await mountCompress(onConfirm)
    await pickFormat(target, '7z')
    await tickProtect(target)
    await fillPasswords(target)
    encryptFilenamesBox(target)?.click()
    await flushMicrotasks()

    confirmButton(target).click()
    await flushMicrotasks()

    expect(onConfirm.mock.calls[0][0]).toMatchObject({
      operationType: 'compress',
      compressPassword: SECRET,
      compressEncryptFilenames: true,
    })
    expect(onConfirm.mock.calls[0][0].destination.endsWith('.7z')).toBe(true)
  })

  it('is absent from a 7z that keeps its names visible, and from a protected zip', async () => {
    const onConfirm = vi.fn<ConfirmFn>()
    const target = await mountCompress(onConfirm)
    await tickProtect(target)
    await fillPasswords(target)
    confirmButton(target).click()
    await flushMicrotasks()
    expect(onConfirm.mock.calls[0][0]).toMatchObject({ compressPassword: SECRET })
    expect(onConfirm.mock.calls[0][0]).not.toHaveProperty('compressEncryptFilenames')

    const second = vi.fn<ConfirmFn>()
    document.body.innerHTML = ''
    const target2 = await mountCompress(second)
    await pickFormat(target2, '7z')
    await tickProtect(target2)
    await fillPasswords(target2)
    confirmButton(target2).click()
    await flushMicrotasks()
    expect(second.mock.calls[0][0]).toMatchObject({ compressPassword: SECRET })
    expect(second.mock.calls[0][0]).not.toHaveProperty('compressEncryptFilenames')
  })

  it('is taken at the gate, so a later edit cannot change it', async () => {
    const { startScanPreviewMock } = await import('./test-transfer-dialog-harness')
    let releaseScan: (value: { previewId: string }) => void = () => {}
    startScanPreviewMock.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          releaseScan = resolve
        }),
    )
    const onConfirm = vi.fn<ConfirmFn>()
    const target = await mountCompress(onConfirm)
    await pickFormat(target, '7z')
    await tickProtect(target)
    await fillPasswords(target)
    encryptFilenamesBox(target)?.click()
    await flushMicrotasks()

    confirmButton(target).click()
    await flushMicrotasks()
    // The section locks while the confirm waits; even a click that lands anyway changes nothing.
    expect(encryptFilenamesBox(target)?.disabled).toBe(true)
    encryptFilenamesBox(target)?.click()
    await pickFormat(target, 'zip')

    releaseScan({ previewId: 'preview-1' })
    await flushMicrotasks()
    expect(onConfirm.mock.calls[0][0]).toMatchObject({ compressPassword: SECRET, compressEncryptFilenames: true })
  })
})

function optionsToggle(target: HTMLElement): HTMLButtonElement {
  const toggle = target.querySelector<HTMLButtonElement>('.options-row button')
  if (!toggle) throw new Error('options toggle not rendered')
  return toggle
}

function summary(target: HTMLElement): string | undefined {
  return target.querySelector('.options-summary')?.textContent.trim()
}

async function toggleOptions(target: HTMLElement): Promise<void> {
  optionsToggle(target).click()
  await tick()
  await flushMicrotasks()
}

describe('TransferDialog: the folded “Options”', () => {
  it('folds format, level, and password away by default, with a summary of what is chosen', async () => {
    const target = mountDialog({ operationType: 'compress' })
    await settleExistsCheck()
    await flushMicrotasks()

    expect(optionsToggle(target).getAttribute('aria-expanded')).toBe('false')
    expect(formatItems(target)).toHaveLength(0)
    expect(checkboxes(target)).toHaveLength(0)
    expect(target.querySelector('.compress-level')).toBeNull()
    expect(summary(target)).toMatch(/^zip · level \d$/)

    await toggleOptions(target)
    expect(optionsToggle(target).getAttribute('aria-expanded')).toBe('true')
    expect(formatItems(target)).toHaveLength(2)
    expect(summary(target)).toBeUndefined()
  })

  it('keeps every choice when folded, and says so in the summary', async () => {
    const target = await mountCompress()
    await pickFormat(target, '7z')
    await tickProtect(target)
    await fillPasswords(target)

    await toggleOptions(target)

    expect(summary(target)).toMatch(/^7z · level \d · password protected$/)
    await toggleOptions(target)
    expect(selectedFormat(target)).toBe('7z')
    expect(checkboxes(target)[0].checked).toBe(true)
  })

  it('stays open, and the toggle is disabled, while the password holds the confirm', async () => {
    const target = await mountCompress()
    await tickProtect(target)

    expect(optionsToggle(target).disabled).toBe(true)
    expect(optionsToggle(target).getAttribute('aria-expanded')).toBe('true')
    optionsToggle(target).click()
    await tick()
    expect(checkboxes(target)).not.toHaveLength(0)

    await fillPasswords(target)
    expect(optionsToggle(target).disabled).toBe(false)
  })

  it('follows a typed .7z ending while folded', async () => {
    const target = mountDialog({ operationType: 'compress' })
    await settleExistsCheck()
    await flushMicrotasks()

    await typePath(target, '/Users/test/dest/photos.7z')

    expect(summary(target)).toMatch(/^7z · level \d$/)
  })
})
