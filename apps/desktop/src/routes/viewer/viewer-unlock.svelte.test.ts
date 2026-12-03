/**
 * The viewer window's unlock prompt. Opening a file in an encrypted zip answered
 * `needsPassword`, so the window asks, hands the password to the container through
 * `unlock_container`, and retries the open. A wrong archive password comes back from
 * that retry (the page re-raises in the retry state); a repo refuses in place.
 */

import { describe, it, expect, vi, beforeEach } from 'vitest'
import type { UnlockOutcome } from '#lib/ipc/bindings.js'
import { UnlockFailure } from '#lib/tauri-commands/unlock.js'

const { unlockContainer, cancelContainerUnlock, forgetContainerPassword } = vi.hoisted(() => ({
  unlockContainer: vi.fn<(request: unknown) => Promise<UnlockOutcome>>(),
  cancelContainerUnlock: vi.fn(() => Promise.resolve()),
  forgetContainerPassword: vi.fn(() => Promise.resolve()),
}))

vi.mock('#lib/tauri-commands/index.js', async () => ({
  unlockContainer,
  cancelContainerUnlock,
  forgetContainerPassword,
  // The real class, so the composable's `failureOf` recognizes what the stub throws.
  UnlockFailure: (
    await vi.importActual<typeof import('#lib/tauri-commands/unlock.js')>('#lib/tauri-commands/unlock.js')
  ).UnlockFailure,
}))

import { createViewerUnlock } from './viewer-unlock.svelte'

const PATH = '/Users/test_user_1/Downloads/locked.zip/photos/beach.jpg'

function setup() {
  const retryOpen = vi.fn(() => Promise.resolve())
  const unlock = createViewerUnlock({ getPath: () => PATH, getVolumeId: () => 'root', retryOpen })
  return { unlock, retryOpen }
}

/** An `unlockContainer` answer the test releases by hand. */
function deferredOutcome() {
  let resolve: (outcome: UnlockOutcome) => void = () => {}
  unlockContainer.mockImplementationOnce(
    () =>
      new Promise<UnlockOutcome>((r) => {
        resolve = r
      }),
  )
  return (outcome: UnlockOutcome) => {
    resolve(outcome)
  }
}

beforeEach(() => {
  vi.clearAllMocks()
})

describe('createViewerUnlock', () => {
  it('raises a prompt named after the archive the file sits in', () => {
    const { unlock } = setup()

    unlock.raise({ container: 'archive', wrongAttempt: false })

    expect(unlock.prompt).toEqual({
      container: 'archive',
      name: 'locked.zip',
      wrongAttempt: false,
      checking: false,
      unreachable: false,
      rejections: 0,
    })
  })

  it('hands an archive password to the file’s container, closes, and retries the open', async () => {
    const { unlock, retryOpen } = setup()
    unlockContainer.mockResolvedValueOnce('stored')
    unlock.raise({ container: 'archive', wrongAttempt: false })

    await unlock.submit({ password: 'open sesame', remember: false })

    expect(unlockContainer).toHaveBeenCalledWith({
      parentVolumeId: 'root',
      path: PATH,
      password: 'open sesame',
      remember: false,
      unlockId: expect.any(String) as string,
    })
    expect(unlock.prompt).toBeNull()
    expect(retryOpen).toHaveBeenCalledTimes(1)
  })

  it('shows the retry state when the retried open says the archive password was wrong', () => {
    const { unlock } = setup()

    unlock.raise({ container: 'archive', wrongAttempt: true })

    expect(unlock.prompt?.wrongAttempt).toBe(true)
  })

  it('re-arms a repo’s prompt in place when it refuses the password', async () => {
    const { unlock, retryOpen } = setup()
    unlockContainer.mockResolvedValueOnce('wrongPassword')
    unlock.raise({ container: 'resticRepo', wrongAttempt: false })

    await unlock.submit({ password: 'nope', remember: true })

    expect(unlock.prompt).toMatchObject({ wrongAttempt: true, checking: false, rejections: 1 })
    expect(retryOpen).not.toHaveBeenCalled()
  })

  it('keeps the prompt up and says so when the unlock never reached the container', async () => {
    const { unlock, retryOpen } = setup()
    unlockContainer.mockRejectedValueOnce(new UnlockFailure({ type: 'timedOut' }))
    unlock.raise({ container: 'archive', wrongAttempt: false })

    await unlock.submit({ password: 'open sesame', remember: false })

    expect(unlock.prompt).toMatchObject({ unreachable: true, checking: false })
    expect(retryOpen).not.toHaveBeenCalled()
  })

  it('drops a check in flight on cancel and ignores its late answer', async () => {
    const { unlock, retryOpen } = setup()
    const answer = deferredOutcome()
    unlock.raise({ container: 'resticRepo', wrongAttempt: false })

    const submitting = unlock.submit({ password: 'open sesame', remember: false })
    expect(unlock.prompt?.checking).toBe(true)
    unlock.cancel()
    answer('unlocked')
    await submitting

    expect(cancelContainerUnlock).toHaveBeenCalledTimes(1)
    expect(unlock.prompt).toBeNull()
    expect(retryOpen).not.toHaveBeenCalled()
  })

  // Regression anchor: a re-raise used to drop the check's id without cancelling it, so the
  // superseded check ran to the end in Rust (reading the entry for nothing).
  it('cancels a check in flight when the prompt is raised again, and ignores its late answer', async () => {
    const { unlock, retryOpen } = setup()
    const answer = deferredOutcome()
    unlock.raise({ container: 'archive', wrongAttempt: false })

    const submitting = unlock.submit({ password: 'open sesame', remember: false })
    const unlockId = (unlockContainer.mock.calls[0]?.[0] as { unlockId: string }).unlockId
    unlock.raise({ container: 'archive', wrongAttempt: false })
    answer('stored')
    await submitting

    expect(cancelContainerUnlock).toHaveBeenCalledExactlyOnceWith(unlockId)
    expect(unlock.prompt).toMatchObject({ checking: false, wrongAttempt: false })
    expect(retryOpen).not.toHaveBeenCalled()
  })

  it('leaves the container’s password alone on cancel, so the panes stay unlocked', () => {
    const { unlock } = setup()
    unlock.raise({ container: 'archive', wrongAttempt: false })

    unlock.cancel()

    expect(unlock.prompt).toBeNull()
    expect(forgetContainerPassword).not.toHaveBeenCalled()
    expect(cancelContainerUnlock).not.toHaveBeenCalled()
  })

  it('ignores a second submit while the first is still checking', async () => {
    const { unlock } = setup()
    const answer = deferredOutcome()
    unlock.raise({ container: 'archive', wrongAttempt: false })

    const first = unlock.submit({ password: 'open sesame', remember: false })
    await unlock.submit({ password: 'again', remember: false })
    answer('stored')
    await first

    expect(unlockContainer).toHaveBeenCalledTimes(1)
  })
})
