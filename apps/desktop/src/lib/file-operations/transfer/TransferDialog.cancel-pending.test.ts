/**
 * Backing out of the transfer setup dialog while its confirm waits for an answer (#1950): the last
 * look at the destination, which a slow disk can hold up. Cancel, ×, and Escape stay live through that
 * wait, and a confirm that wakes to a cancel dispatches NOTHING: the data-safety line. It never waits
 * for the scan preview (#1975). `../delete/DeleteDialog.cancel-pending.svelte.test.ts` pins the delete side.
 */

import { describe, it, expect, vi } from 'vitest'
import {
  cancelScanPreviewMock,
  startScanPreviewMock,
  localMoveIsRenameMock,
  flushMicrotasks,
  mountDialog,
  deferred,
  confirmButton,
  cancelButton,
  closeButton,
  type ConfirmFn,
} from './test-transfer-dialog-harness'

describe('TransferDialog backed out of while a confirm is pending', () => {
  it.each([
    [
      'the Cancel button',
      (target: HTMLElement) => {
        cancelButton(target).click()
      },
    ],
    // The × reaches `ModalDialog`'s `onclose` whatever the footer looks like.
    [
      'the ×',
      (target: HTMLElement) => {
        closeButton(target).click()
      },
    ],
    [
      'Escape',
      (target: HTMLElement) => {
        const dialog = target.querySelector('[role="dialog"]') ?? target
        dialog.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))
      },
    ],
  ])('%s during a pending confirm closes, frees the preview, and never dispatches', async (_route, backOut) => {
    const pendingScan = deferred<{ previewId: string }>()
    startScanPreviewMock.mockReturnValue(pendingScan.promise)

    const onConfirm = vi.fn<ConfirmFn>()
    const onCancel = vi.fn()
    const target = mountDialog({ onConfirm, onCancel })
    await flushMicrotasks()
    const lastLook = deferred<boolean>()
    localMoveIsRenameMock.mockReturnValueOnce(lastLook.promise)
    confirmButton(target).click()
    await flushMicrotasks()
    expect(onConfirm).not.toHaveBeenCalled()
    expect(cancelButton(target).disabled, 'Cancel stays live while a confirm is pending').toBe(false)

    backOut(target)
    await flushMicrotasks()

    expect(onCancel, 'backing out closes at once').toHaveBeenCalledTimes(1)
    // Freed by the dialog's own id, before the start has even answered: the backend
    // tombstones it, so the late start walks nothing.
    expect(cancelScanPreviewMock).toHaveBeenCalledWith('preview-1')

    lastLook.resolve(false)
    pendingScan.resolve({ previewId: 'preview-1' })
    await flushMicrotasks()

    expect(onConfirm, 'a cancelled confirm never dispatches').not.toHaveBeenCalled()
  })

  it('a confirm never waits for the scan preview, and one that answers late stays its operation’s', async () => {
    const pendingScan = deferred<{ previewId: string }>()
    startScanPreviewMock.mockReturnValue(pendingScan.promise)
    const onConfirm = vi.fn<ConfirmFn>()
    const target = mountDialog({ onConfirm })
    await flushMicrotasks()
    confirmButton(target).click()
    await flushMicrotasks()
    expect(onConfirm).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ previewId: 'preview-1' }))

    pendingScan.resolve({ previewId: 'preview-1' })
    await flushMicrotasks()
    expect(cancelScanPreviewMock).not.toHaveBeenCalled()
  })

  it('a confirm that dispatched keeps its preview: a late Cancel frees nothing', async () => {
    const onConfirm = vi.fn<ConfirmFn>()
    const onCancel = vi.fn()
    const target = mountDialog({ onConfirm, onCancel })
    await flushMicrotasks()
    confirmButton(target).click()
    await flushMicrotasks()
    expect(onConfirm).toHaveBeenCalledTimes(1)

    closeButton(target).click()
    await flushMicrotasks()

    expect(cancelScanPreviewMock, 'the operation owns the preview now').not.toHaveBeenCalled()
    expect(onCancel).not.toHaveBeenCalled()
  })
})
