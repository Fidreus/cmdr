import { describe, expect, it } from 'vitest'
import { planCompletionToasts, type TransferCompleteToastInput } from './transfer-complete-toast'

describe('a copy out of a disk image nobody could check', () => {
  const out = (over: Partial<TransferCompleteToastInput> = {}): TransferCompleteToastInput => ({
    operationType: 'copy',
    filesProcessed: 1,
    filesSkipped: 0,
    fileCount: 1,
    folderCount: 0,
    sourceUnchecked: true,
    ...over,
  })

  it('says so, calmly', () => {
    expect(planCompletionToasts(out(), { keptOpen: false, doneToasts: true })).toMatchObject({
      message: 'Copied 1 file. Cmdr couldn’t check the disk image for damage.',
      level: 'info',
    })
  })

  it('still speaks with the done notifications off, and beside a dialog kept open', () => {
    expect(planCompletionToasts(out(), { keptOpen: false, doneToasts: false }).message).not.toBeNull()
    expect(planCompletionToasts(out(), { keptOpen: true, doneToasts: true }).message).not.toBeNull()
  })

  it('says nothing about an image that was checked', () => {
    expect(planCompletionToasts(out({ sourceUnchecked: false }), { keptOpen: false, doneToasts: true })).toMatchObject({
      message: 'Copied 1 file.',
      level: 'success',
    })
  })
})
