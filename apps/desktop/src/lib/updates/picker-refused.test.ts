/**
 * A picker that answered nothing: a person's cancel stays silent, and a panel macOS refused to
 * make (after a silent update replaced the bundle, CRASH-466RV) says a restart fixes it.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest'

const addToast = vi.hoisted(() => vi.fn())
vi.mock('#lib/ui/toast/index.js', () => ({ addToast }))
const takeEmptyPickReason = vi.hoisted(() => vi.fn<() => Promise<'cancelled' | 'panel_refused'>>())
vi.mock('#lib/tauri-commands/index.js', () => ({ takeEmptyPickReason, relaunchApp: vi.fn() }))

import { noticeIfPickerRefused } from './picker-refused'
import PickerRefusedToastContent from './PickerRefusedToastContent.svelte'

beforeEach(() => {
  addToast.mockClear()
  takeEmptyPickReason.mockReset()
})

describe('noticeIfPickerRefused', () => {
  it('says nothing after a cancel', async () => {
    takeEmptyPickReason.mockResolvedValue('cancelled')
    await noticeIfPickerRefused()
    expect(addToast).not.toHaveBeenCalled()
  })

  it('raises the restart toast when macOS refused the panel', async () => {
    takeEmptyPickReason.mockResolvedValue('panel_refused')
    await noticeIfPickerRefused()
    expect(addToast).toHaveBeenCalledWith(PickerRefusedToastContent, {
      id: 'picker-refused',
      level: 'warn',
      dismissal: 'persistent',
    })
  })

  it('leaves a cancel at that when the backend can’t be asked', async () => {
    takeEmptyPickReason.mockRejectedValue(new Error('no bridge'))
    await noticeIfPickerRefused()
    expect(addToast).not.toHaveBeenCalled()
  })
})
