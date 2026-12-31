import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const { heard, addToastForPane, dismissToast } = vi.hoisted(() => ({
  heard: { tell: () => {} },
  addToastForPane: vi.fn(),
  dismissToast: vi.fn(),
}))
vi.mock('#lib/tauri-commands/index.js', () => ({
  onPasteChecksPhone: (handler: () => void) => {
    heard.tell = handler
    return Promise.resolve(() => {})
  },
}))
vi.mock('#lib/ui/toast/index.js', () => ({ addToastForPane, dismissToast }))

import { PHONE_CHECK_TOAST_DELAY_MS, sayingWhilePhoneIsChecked, startPhoneCheckListener } from './paste-phone-check'

/** A read that ends when the test says. */
function pendingRead() {
  let end = (_files: string) => {}
  const answer = new Promise<string>((resolve) => {
    end = resolve
  })
  return { read: () => answer, end }
}

describe('while ⌘V waits for a phone', () => {
  beforeEach(async () => {
    vi.useFakeTimers()
    vi.clearAllMocks()
    await startPhoneCheckListener()
  })
  afterEach(() => {
    vi.useRealTimers()
  })

  it('says so after a moment, in the pane, until the answer comes', async () => {
    const { read, end } = pendingRead()
    const pasted = sayingWhilePhoneIsChecked('right', read)
    heard.tell()
    vi.advanceTimersByTime(PHONE_CHECK_TOAST_DELAY_MS - 1)
    expect(addToastForPane).not.toHaveBeenCalled()

    vi.advanceTimersByTime(1)
    expect(addToastForPane).toHaveBeenCalledExactlyOnceWith(
      'right',
      'Checking your phone…',
      expect.objectContaining({ id: 'paste-checks-phone-right', dismissal: 'persistent' }),
    )
    expect(dismissToast).not.toHaveBeenCalled()

    end('files')
    expect(await pasted).toBe('files')
    expect(dismissToast).toHaveBeenCalledExactlyOnceWith('paste-checks-phone-right')
  })

  it('says nothing for a phone that answers at once', async () => {
    const { read, end } = pendingRead()
    const pasted = sayingWhilePhoneIsChecked('left', read)
    heard.tell()
    end('files')
    await pasted
    vi.advanceTimersByTime(PHONE_CHECK_TOAST_DELAY_MS * 2)
    expect(addToastForPane).not.toHaveBeenCalled()
  })

  it('says nothing while no phone is asked, however slow the read', async () => {
    const { read, end } = pendingRead()
    const pasted = sayingWhilePhoneIsChecked('left', read)
    vi.advanceTimersByTime(PHONE_CHECK_TOAST_DELAY_MS * 10)
    end('files')
    await pasted
    heard.tell()
    vi.advanceTimersByTime(PHONE_CHECK_TOAST_DELAY_MS * 10)
    expect(addToastForPane).not.toHaveBeenCalled()
    expect(dismissToast).not.toHaveBeenCalled()
  })

  it('stops saying it when the read breaks down', async () => {
    const pasted = sayingWhilePhoneIsChecked('left', () => {
      heard.tell()
      vi.advanceTimersByTime(PHONE_CHECK_TOAST_DELAY_MS)
      return Promise.reject(new Error('gone'))
    })
    await expect(pasted).rejects.toThrow('gone')
    expect(dismissToast).toHaveBeenCalledOnce()
  })
})
