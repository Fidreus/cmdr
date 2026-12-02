/**
 * "Protect with a password" in the Compress dialog, as the dialog gates it.
 *
 * The box is off by default. Ticked, a confirm waits for a password that is
 * non-empty and typed twice the same, on EVERY route to a confirm: the button,
 * the Background button, Enter in a field, and an MCP `dialog_confirm`. The
 * password rides the one confirm payload, for a compress only, and only when the
 * box is ticked.
 */

import { describe, it, expect, vi } from 'vitest'
import { tick } from 'svelte'
import type { TransferConfirmer } from '#lib/file-explorer/pane/dialogs/dialog-props.js'
import {
  confirmButton,
  clickToggle,
  flushMicrotasks,
  mountDialog,
  settleExistsCheck,
  startScanPreviewMock,
  type ConfirmFn,
  openCompressOptions,
} from './test-transfer-dialog-harness'

const SECRET = 'correct horse battery staple'

async function mountCompress(opts: {
  onConfirm?: ConfirmFn
  registerConfirmer?: (c: TransferConfirmer) => () => void
}) {
  const target = mountDialog({ operationType: 'compress', ...opts })
  await settleExistsCheck()
  await flushMicrotasks()
  await openCompressOptions(target)
  return target
}

async function tickProtect(target: HTMLElement): Promise<void> {
  const box = target.querySelector<HTMLInputElement>('.compress-encryption input[type="checkbox"]')
  if (!box) throw new Error('protect checkbox not rendered')
  box.click()
  await flushMicrotasks()
}

/** The password and confirm fields; they come after the path box in the DOM. */
function passwordFields(target: HTMLElement): HTMLInputElement[] {
  return Array.from(target.querySelectorAll<HTMLInputElement>('.compress-encryption input.text-field-control'))
}

async function typeInto(input: HTMLInputElement, text: string): Promise<void> {
  input.value = text
  input.dispatchEvent(new Event('input', { bubbles: true }))
  await tick()
}

async function fill(target: HTMLElement, password: string, confirm: string): Promise<void> {
  const [first, second] = passwordFields(target)
  await typeInto(first, password)
  await typeInto(second, confirm)
}

function backgroundButton(target: HTMLElement): HTMLButtonElement {
  const found = Array.from(target.querySelectorAll<HTMLButtonElement>('button')).find((b) =>
    b.textContent.includes('Background'),
  )
  if (!found) throw new Error('background button not rendered')
  return found
}

describe('TransferDialog: protect a compress with a password', () => {
  it('is off by default, with no fields and a confirm that carries no password', async () => {
    const onConfirm = vi.fn<ConfirmFn>()
    const target = await mountCompress({ onConfirm })

    expect(target.querySelector<HTMLInputElement>('.compress-encryption input[type="checkbox"]')?.checked).toBe(false)
    expect(passwordFields(target)).toHaveLength(0)

    confirmButton(target).click()
    await flushMicrotasks()
    expect(onConfirm).toHaveBeenCalledOnce()
    expect(onConfirm.mock.calls[0][0]).not.toHaveProperty('compressPassword')
  })

  it('places the fields after the path box, so the first text field is still the path', async () => {
    const target = await mountCompress({})
    await tickProtect(target)

    const all = Array.from(target.querySelectorAll<HTMLInputElement>('input.text-field-control'))
    expect(all[0].getAttribute('aria-label')).toBe('Destination path')
    expect(passwordFields(target)).toHaveLength(2)
    expect(all.indexOf(passwordFields(target)[0])).toBeGreaterThan(0)
  })

  it('disables Compress and Background while ticked with an empty password', async () => {
    const target = await mountCompress({})
    expect(confirmButton(target).disabled).toBe(false)

    await tickProtect(target)

    expect(confirmButton(target).disabled).toBe(true)
    expect(backgroundButton(target).disabled).toBe(true)
  })

  it('stays disabled while the two passwords differ, then enables when they match', async () => {
    const target = await mountCompress({})
    await tickProtect(target)

    await fill(target, SECRET, 'something else')
    expect(confirmButton(target).disabled).toBe(true)
    expect(backgroundButton(target).disabled).toBe(true)
    expect(target.querySelector('.compress-encryption .mismatch')).not.toBeNull()

    await fill(target, SECRET, SECRET)
    expect(confirmButton(target).disabled).toBe(false)
    expect(backgroundButton(target).disabled).toBe(false)
  })

  it('sends the password in the one confirm payload once it matches', async () => {
    const onConfirm = vi.fn<ConfirmFn>()
    const target = await mountCompress({ onConfirm })
    await tickProtect(target)
    await fill(target, SECRET, SECRET)

    confirmButton(target).click()
    await flushMicrotasks()

    expect(onConfirm).toHaveBeenCalledOnce()
    expect(onConfirm.mock.calls[0][0]).toMatchObject({ operationType: 'compress', compressPassword: SECRET })
  })

  it('with the password shown, one field is enough to confirm', async () => {
    const onConfirm = vi.fn<ConfirmFn>()
    const target = await mountCompress({ onConfirm })
    await tickProtect(target)
    const reveal = target.querySelector<HTMLButtonElement>('.compress-encryption button.reveal-toggle')
    if (!reveal) throw new Error('reveal toggle not rendered')
    reveal.click()
    await flushMicrotasks()
    expect(passwordFields(target)).toHaveLength(1)
    await typeInto(passwordFields(target)[0], SECRET)

    expect(confirmButton(target).disabled).toBe(false)
    confirmButton(target).click()
    await flushMicrotasks()
    expect(onConfirm.mock.calls[0][0]).toMatchObject({ compressPassword: SECRET })
  })

  it('takes the password when the gate passes, so an edit while the confirm awaits the scan never drops it', async () => {
    let releaseScan: (value: { previewId: string }) => void = () => {}
    startScanPreviewMock.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          releaseScan = resolve
        }),
    )
    const onConfirm = vi.fn<ConfirmFn>()
    const target = await mountCompress({ onConfirm })
    await tickProtect(target)
    await fill(target, SECRET, SECRET)

    confirmButton(target).click()
    await flushMicrotasks()
    expect(onConfirm).not.toHaveBeenCalled()
    // The section locks while the confirm is on its way.
    expect(passwordFields(target).every((field) => field.disabled)).toBe(true)
    // Even an edit that lands anyway (a tool writing the field) can't turn it unprotected.
    await typeInto(passwordFields(target)[1], 'typo')

    releaseScan({ previewId: 'preview-1' })
    await flushMicrotasks()
    expect(onConfirm).toHaveBeenCalledOnce()
    expect(onConfirm.mock.calls[0][0].compressPassword).toBe(SECRET)
  })

  it('Enter in a field presses nothing while the state is invalid, and confirms once valid', async () => {
    const onConfirm = vi.fn<ConfirmFn>()
    const target = await mountCompress({ onConfirm })
    await tickProtect(target)
    await fill(target, SECRET, 'nope')

    const enter = () =>
      passwordFields(target)[1].dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }),
      )
    enter()
    await flushMicrotasks()
    expect(onConfirm).not.toHaveBeenCalled()

    await fill(target, SECRET, SECRET)
    enter()
    await flushMicrotasks()
    // One press: the field claims the key, so the dialog's own Enter doesn't confirm a second time.
    expect(onConfirm).toHaveBeenCalledOnce()
    expect(onConfirm.mock.calls[0][0].compressPassword).toBe(SECRET)
  })

  it('refuses an MCP dialog_confirm while the password is empty, so it can never bypass the gate', async () => {
    const onConfirm = vi.fn<ConfirmFn>()
    const captured: { press?: TransferConfirmer } = {}
    const target = await mountCompress({
      onConfirm,
      registerConfirmer: (confirm) => {
        captured.press = confirm
        return () => {}
      },
    })
    await tickProtect(target)

    const verdict = await captured.press?.(undefined, { mcpRequestId: 'req-1' })

    expect(verdict).toBe('notStarted')
    expect(onConfirm).not.toHaveBeenCalled()
  })

  it('unticking drops the password, and a later confirm carries none', async () => {
    const onConfirm = vi.fn<ConfirmFn>()
    const target = await mountCompress({ onConfirm })
    await tickProtect(target)
    await fill(target, SECRET, SECRET)

    await tickProtect(target) // off again

    expect(passwordFields(target)).toHaveLength(0)
    expect(confirmButton(target).disabled).toBe(false)
    confirmButton(target).click()
    await flushMicrotasks()
    expect(onConfirm.mock.calls[0][0]).not.toHaveProperty('compressPassword')
  })

  it('leaving Compress forgets the password, and a Copy confirm never carries one', async () => {
    const onConfirm = vi.fn<ConfirmFn>()
    const target = await mountCompress({ onConfirm })
    await tickProtect(target)
    await fill(target, SECRET, SECRET)

    clickToggle(target, 'Copy')
    await flushMicrotasks()
    // Let the section's slide-out finish, or its teardown lands after the test.
    await new Promise((resolve) => setTimeout(resolve, 600))
    // (The section itself slides out; what matters is the gate and the payload.)
    expect(confirmButton(target).disabled).toBe(false)

    confirmButton(target).click()
    await flushMicrotasks()
    expect(onConfirm).toHaveBeenCalledOnce()
    expect(onConfirm.mock.calls[0][0].operationType).toBe('copy')
    expect(JSON.stringify(onConfirm.mock.calls[0][0])).not.toContain(SECRET)
  })

  it('does not show the section in Copy mode', async () => {
    const target = mountDialog({ operationType: 'copy' })
    await flushMicrotasks()
    expect(target.querySelector('.compress-encryption')).toBeNull()
  })
})
