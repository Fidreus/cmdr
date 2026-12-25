/**
 * The Enter typed while F5/F6 waited for its rows (ERR-MESYQ), handed to the dialog as
 * `queuedKey` (`pane/file-operations/pending-press-keys.ts`). It confirms the way a person's
 * Enter would, once the destination check has answered.
 */

import { describe, it, expect, vi } from 'vitest'
import {
  destinationExistsMock,
  destinationWriteAccessMock,
  flushMicrotasks,
  mountDialog,
  settleExistsCheck,
  type ConfirmFn,
} from './test-transfer-dialog-harness'

describe('a key typed while the press waited', () => {
  it('confirms on a queued Enter, with no key pressed in the dialog', async () => {
    const onConfirm = vi.fn<ConfirmFn>()
    mountDialog({ onConfirm, queuedKey: 'Enter' })
    await settleExistsCheck()
    await flushMicrotasks()

    expect(onConfirm).toHaveBeenCalledTimes(1)
  })

  it('waits for the destination check, not confirming before it answered', async () => {
    const onConfirm = vi.fn<ConfirmFn>()
    mountDialog({ onConfirm, queuedKey: 'Enter' })
    await flushMicrotasks()

    expect(destinationExistsMock).not.toHaveBeenCalled()
    expect(onConfirm).not.toHaveBeenCalled()
  })

  it('stops a queued Enter at a folder that takes no writes, like a person’s Enter', async () => {
    destinationWriteAccessMock.mockResolvedValue({ kind: 'unwritable', reason: 'noPermission' })
    const onConfirm = vi.fn<ConfirmFn>()
    mountDialog({ destinationPath: '/Users/other/private', onConfirm, queuedKey: 'Enter' })
    await settleExistsCheck()
    await flushMicrotasks()

    expect(onConfirm).not.toHaveBeenCalled()
  })

  it('confirms on a queued F2 with the payload Enter sends, started in the background', async () => {
    const onEnter = vi.fn<ConfirmFn>()
    mountDialog({ onConfirm: onEnter, queuedKey: 'Enter' })
    const onF2 = vi.fn<ConfirmFn>()
    mountDialog({ onConfirm: onF2, queuedKey: 'F2' })
    await settleExistsCheck()
    await flushMicrotasks()

    expect(onF2).toHaveBeenCalledTimes(1)
    expect(onEnter.mock.calls[0][0].startInBackground).toBeUndefined()
    expect(onF2.mock.calls[0][0]).toEqual({ ...onEnter.mock.calls[0][0], startInBackground: true })
  })

  it('stops a queued F2 at a folder that takes no writes too', async () => {
    destinationWriteAccessMock.mockResolvedValue({ kind: 'unwritable', reason: 'noPermission' })
    const onConfirm = vi.fn<ConfirmFn>()
    mountDialog({ destinationPath: '/Users/other/private', onConfirm, queuedKey: 'F2' })
    await settleExistsCheck()
    await flushMicrotasks()

    expect(onConfirm).not.toHaveBeenCalled()
  })

  it('does nothing by itself with no queued key', async () => {
    const onCancel = vi.fn()
    const onConfirm = vi.fn<ConfirmFn>()
    mountDialog({ onCancel, onConfirm })
    await settleExistsCheck()
    await flushMicrotasks()

    expect(onCancel).not.toHaveBeenCalled()
    expect(onConfirm).not.toHaveBeenCalled()
  })
})
