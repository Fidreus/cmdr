/**
 * What the update flow does when the license doesn't include the new version. The backend decides, and whether to ask;
 * these pin that nothing installs, that the question opens once, and that the words are honest.
 */

import { flushSync, tick } from 'svelte'
import { SvelteMap } from 'svelte/reactivity'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const mocks = vi.hoisted(() => ({
  onboarded: true,
  addToast: vi.fn(),
  dismissToast: vi.fn(),
  checkForUpdate: vi.fn(),
  downloadUpdate: vi.fn(() => Promise.resolve()),
  installUpdate: vi.fn(() => Promise.resolve({ securityNotice: null })),
  trackEvent: vi.fn(),
  chooseUpdates: vi.fn(() => Promise.resolve()),
  markUpdateQuestionShown: vi.fn(() => Promise.resolve()),
  updateWriteBlocker: vi.fn((): Promise<string | null> => Promise.resolve(null)),
  autoCheck: false,
  emitTo: vi.fn((_window: string, _event: string, _payload: unknown) => Promise.resolve()),
  logger: { debug: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn() },
}))

vi.mock('#lib/tauri-commands/index.js', () => ({
  checkForUpdate: mocks.checkForUpdate,
  downloadUpdate: mocks.downloadUpdate,
  installUpdate: mocks.installUpdate,
  updateWriteBlocker: mocks.updateWriteBlocker,
  updateBundlePath: vi.fn(() => Promise.resolve(null)),
  updateCheckDueIn: vi.fn(() => Promise.resolve(null)),
  recordUpdateCheck: vi.fn(() => Promise.resolve()),
  trackEvent: mocks.trackEvent,
  chooseUpdates: mocks.chooseUpdates,
  markUpdateQuestionShown: mocks.markUpdateQuestionShown,
}))
vi.mock('#lib/ui/toast/index.js', () => ({ addToast: mocks.addToast, dismissToast: mocks.dismissToast }))
vi.mock('#lib/settings/settings-store.js', () => ({
  getSetting: vi.fn((id: string) => {
    if (id === 'onboarding.completed') return mocks.onboarded
    return id === 'updates.autoCheck' && mocks.autoCheck
  }),
  setSetting: vi.fn(),
  forceSave: vi.fn(() => Promise.resolve(true)),
  onSpecificSettingChange: vi.fn(() => () => {}),
}))
vi.mock('@tauri-apps/api/event', () => ({ emitTo: mocks.emitTo, listen: vi.fn(() => Promise.resolve(() => {})) }))
vi.mock('@tauri-apps/api/app', () => ({ getVersion: vi.fn(() => Promise.resolve('0.69.0')) }))
vi.mock('#lib/logging/logger.js', () => ({ getAppLogger: () => mocks.logger }))

import {
  _resetUpdaterStateForTest,
  checkForUpdates,
  notifyOnboardingComplete,
  runMenuTriggeredCheck,
  startUpdateChecker,
  updateState,
} from './updater.svelte'
import {
  answerUpdateQuestion,
  dismissUpdateQuestion,
  dropOutdatedUpdateQuestion,
  QUESTION_SEEN_AFTER_MS,
  updateQuestion,
  watchOverlaysForUpdateQuestion,
} from './update-question.svelte'
import { followUpdateTerms } from './follow-update-terms'
import { shareUpdateState } from './shared-update-state.svelte'
import { formatUpdateStatus } from './update-status-text'
import { UpdateDownloadFailure } from './update-download-failure'
import { UpdateInstallFailure } from './update-install-failure'
import type { LicenseHold } from './update-state.svelte'
import { _resetOpenDialogsForTesting, markDialogClosed, markDialogOpen } from '#lib/ui/open-dialogs.svelte.js'

const HOLD: LicenseHold = {
  kind: 'heldByLicense',
  available: '0.70.0',
  lastDay: '2027-10-21',
  reason: 'awaitingChoice',
  managed: false,
  ask: true,
  stagedWithdrawn: false,
}

/** What `+page.svelte` holds in `$state`: whether the palette or a pane's own overlay is up. */
function overlayFlag(open: boolean): { open: boolean } {
  const flags = new SvelteMap([['open', open]])
  return {
    get open() {
      return flags.get('open') === true
    },
    set open(value: boolean) {
      flags.set('open', value)
    },
  }
}

/** The question opens a moment after the screen is free, behind whatever waited for it too. */
async function settled(): Promise<void> {
  flushSync()
  await tick()
  await tick()
}

function lastReport(): Record<string, string> | undefined {
  return mocks.trackEvent.mock.calls.at(-1)?.[1] as Record<string, string> | undefined
}

function expectNothingLoggedAsAProblem(): void {
  expect(mocks.logger.warn).not.toHaveBeenCalled()
  expect(mocks.logger.error).not.toHaveBeenCalled()
}

beforeEach(() => {
  vi.useFakeTimers()
  _resetUpdaterStateForTest()
  _resetOpenDialogsForTesting()
  vi.clearAllMocks()
  mocks.onboarded = true
  mocks.autoCheck = false
  startUpdateChecker()()
})

afterEach(() => {
  vi.useRealTimers()
})

describe('a version the license doesn’t include', () => {
  it('installs nothing, asks, and says it was asked', async () => {
    mocks.checkForUpdate.mockResolvedValueOnce(HOLD)

    await checkForUpdates('poll')

    expect(mocks.downloadUpdate).not.toHaveBeenCalled()
    expect(updateState.status).toBe('idle')
    await settled()
    expect(updateQuestion.hold).toEqual(HOLD)
    vi.advanceTimersByTime(QUESTION_SEEN_AFTER_MS)
    expect(mocks.markUpdateQuestionShown).toHaveBeenCalledExactlyOnceWith('0.70.0')
    expect(lastReport()).toEqual({
      trigger: 'poll',
      outcome: 'held_by_license',
      failure: 'none',
      staged_version: 'none',
    })
    expectNothingLoggedAsAProblem()
  })

  it('takes down the toast of a manual check once it asks, since the toast would send them to Settings for the same', async () => {
    markDialogOpen('transfer-progress')
    mocks.checkForUpdate.mockResolvedValueOnce(HOLD)
    await runMenuTriggeredCheck()
    await settled()
    expect(mocks.dismissToast).not.toHaveBeenCalledWith('update-check')

    markDialogClosed('transfer-progress')
    await settled()
    expect(updateQuestion.hold).toEqual(HOLD)
    expect(mocks.dismissToast).toHaveBeenCalledWith('update-check')
  })

  it('doesn’t ask when the backend says it already did, and still never says up to date', async () => {
    mocks.checkForUpdate.mockResolvedValueOnce({ ...HOLD, ask: false })

    await checkForUpdates('command')

    expect(updateQuestion.hold).toBeNull()
    expect(formatUpdateStatus(updateState)).toBe(
      'Cmdr 0.70.0 is out, but your license includes updates only until October 21, 2027. Choose what to do in your license settings.',
    )
  })

  it('says why a manual check brings nothing to someone who stays on their version', async () => {
    mocks.checkForUpdate.mockResolvedValueOnce({ ...HOLD, reason: 'stayingOnVersion', ask: false })

    await checkForUpdates('settings')

    expect(formatUpdateStatus(updateState)).toBe(
      'Cmdr 0.70.0 is out, and you chose to stay on the version you have. You can change that in your license settings.',
    )
  })

  it('waits for the onboarding to end before asking', async () => {
    _resetUpdaterStateForTest()
    mocks.checkForUpdate.mockResolvedValueOnce(HOLD)
    await checkForUpdates('startup')
    expect(updateQuestion.hold).toBeNull()
    expect(mocks.markUpdateQuestionShown).not.toHaveBeenCalled()

    await notifyOnboardingComplete()

    await settled()
    expect(updateQuestion.hold).toEqual(HOLD)
    vi.advanceTimersByTime(QUESTION_SEEN_AFTER_MS)
    expect(mocks.markUpdateQuestionShown).toHaveBeenCalledOnce()
  })

  it('waits for whatever dialog is open, and asks once it’s gone', async () => {
    markDialogOpen('transfer-progress')
    mocks.checkForUpdate.mockResolvedValueOnce(HOLD)
    await checkForUpdates('poll')
    vi.advanceTimersByTime(QUESTION_SEEN_AFTER_MS)
    expect(updateQuestion.hold).toBeNull()
    expect(mocks.markUpdateQuestionShown).not.toHaveBeenCalled()

    // The transfer's own question comes up over its progress, so there's no gap to slip into.
    markDialogOpen('operation-conflict')
    markDialogClosed('transfer-progress')
    await settled()
    expect(updateQuestion.hold).toBeNull()

    markDialogClosed('operation-conflict')
    await settled()
    expect(updateQuestion.hold).toEqual(HOLD)
  })

  it('waits for the command palette and the panes’ own overlays too', async () => {
    const overlay = overlayFlag(true)
    const stop = watchOverlaysForUpdateQuestion(() => overlay.open)
    mocks.checkForUpdate.mockResolvedValueOnce(HOLD)
    await checkForUpdates('poll')
    expect(updateQuestion.hold).toBeNull()

    overlay.open = false
    await settled()
    expect(updateQuestion.hold).toEqual(HOLD)
    stop()
  })

  it('asks nothing once the reason went away while it waited', async () => {
    markDialogOpen('transfer-progress')
    mocks.checkForUpdate.mockResolvedValueOnce(HOLD)
    await checkForUpdates('poll')
    dropOutdatedUpdateQuestion()

    markDialogClosed('transfer-progress')
    await settled()

    expect(updateQuestion.hold).toBeNull()
  })

  it('doesn’t count as asked when a stray Escape closes it at once', async () => {
    mocks.checkForUpdate.mockResolvedValueOnce(HOLD)
    await checkForUpdates('poll')
    await settled()
    dismissUpdateQuestion()
    vi.advanceTimersByTime(QUESTION_SEEN_AFTER_MS)
    expect(mocks.markUpdateQuestionShown).not.toHaveBeenCalled()
  })

  it('asks nobody whose install only their IT team can update', async () => {
    mocks.updateWriteBlocker.mockResolvedValueOnce('notWritableStandardUser')
    mocks.checkForUpdate.mockResolvedValueOnce(HOLD)

    await checkForUpdates('poll')

    expect(updateQuestion.hold).toBeNull()
    expect(updateState.license).toEqual(HOLD)
    vi.advanceTimersByTime(QUESTION_SEEN_AFTER_MS)
    expect(mocks.markUpdateQuestionShown).not.toHaveBeenCalled()
  })

  it('stops naming the old end of updates once a renewal arrived, and checks if checks are on', async () => {
    mocks.checkForUpdate.mockResolvedValueOnce({ ...HOLD, ask: false })
    await checkForUpdates('poll')
    followUpdateTerms(false)
    expect(updateState.license).toBeNull()
    expect(formatUpdateStatus(updateState)).toBe('')
    expect(mocks.checkForUpdate).toHaveBeenCalledOnce()

    mocks.autoCheck = true
    mocks.checkForUpdate.mockResolvedValueOnce({ ...HOLD, ask: false })
    await checkForUpdates('poll')
    mocks.checkForUpdate.mockResolvedValueOnce({ kind: 'available', version: '0.70.0' })
    followUpdateTerms(false)
    await vi.waitFor(() => {
      expect(updateState.status).toBe('ready')
    })
    // Not a person asking, so an organization that turned automatic checks off still has its say.
    expect(mocks.checkForUpdate).toHaveBeenLastCalledWith('poll')
  })

  it('checks right away after a choice', async () => {
    mocks.checkForUpdate.mockResolvedValueOnce({ kind: 'upToDate' })
    followUpdateTerms(true)
    await vi.waitFor(() => {
      expect(mocks.checkForUpdate).toHaveBeenCalledExactlyOnceWith('license_choice')
    })
  })

  it('tells the Settings window how the update after a choice goes', async () => {
    const statuses = () =>
      mocks.emitTo.mock.calls.map(([window, event, state]) => {
        expect([window, event]).toEqual(['settings', 'update-state'])
        return (state as { status: string }).status
      })
    const stop = shareUpdateState()
    flushSync()
    mocks.emitTo.mockClear()
    mocks.checkForUpdate.mockResolvedValueOnce({ kind: 'available', version: '0.70.0' })
    followUpdateTerms(true)
    await vi.waitFor(() => {
      expect(statuses().at(-1)).toBe('ready')
    })
    expect(statuses()).toContain('downloading')
    stop()

    // With that one staged already, nothing changes on the way, and Settings still hears where it stands.
    mocks.emitTo.mockClear()
    mocks.checkForUpdate.mockResolvedValueOnce({ kind: 'available', version: '0.70.0' })
    followUpdateTerms(true)
    await vi.waitFor(() => {
      expect(statuses()).toEqual(['ready'])
    })
  })

  it('drops the question, open or waiting, once it was settled elsewhere', async () => {
    mocks.checkForUpdate.mockResolvedValueOnce(HOLD)
    await checkForUpdates('poll')
    dropOutdatedUpdateQuestion()
    expect(updateQuestion.hold).toBeNull()

    _resetUpdaterStateForTest()
    mocks.checkForUpdate.mockResolvedValueOnce(HOLD)
    await checkForUpdates('startup')
    dropOutdatedUpdateQuestion()
    await notifyOnboardingComplete()
    expect(updateQuestion.hold).toBeNull()
    expect(mocks.chooseUpdates).not.toHaveBeenCalled()
  })

  it('changes nothing when dismissed, and saves an answer', async () => {
    mocks.checkForUpdate.mockResolvedValue(HOLD)
    await checkForUpdates('poll')
    await settled()
    dismissUpdateQuestion()
    expect(updateQuestion.hold).toBeNull()
    expect(mocks.chooseUpdates).not.toHaveBeenCalled()

    await checkForUpdates('poll')
    await settled()
    await answerUpdateQuestion('personalUse')
    expect(updateQuestion.hold).toBeNull()
    expect(mocks.chooseUpdates).toHaveBeenCalledExactlyOnceWith('personalUse')
    mocks.checkForUpdate.mockReset()
  })

  it('takes the restart prompt down when the staged update was withdrawn, and keeps a kept one', async () => {
    mocks.checkForUpdate.mockResolvedValueOnce({ kind: 'available', version: '0.70.0' })
    await checkForUpdates('poll')
    expect(updateState.status).toBe('ready')

    mocks.checkForUpdate.mockResolvedValueOnce({ ...HOLD, available: '0.71.0' })
    await checkForUpdates('poll')
    expect(updateState.status).toBe('ready')
    expect(updateQuestion.hold).toBeNull()

    const stays: LicenseHold = { ...HOLD, reason: 'stayingOnVersion', ask: false, stagedWithdrawn: true }
    mocks.checkForUpdate.mockResolvedValueOnce(stays)
    await checkForUpdates('license_choice')
    expect(mocks.dismissToast).toHaveBeenCalledWith('update')
    expect(updateState.status).toBe('idle')
    expect(updateState.update).toBeNull()
    expect(updateState.license).toEqual(stays)
  })

  it.each([
    [
      'download',
      () => mocks.downloadUpdate.mockRejectedValueOnce(new UpdateDownloadFailure({ type: 'heldByLicense' })),
    ],
    ['install', () => mocks.installUpdate.mockRejectedValueOnce(new UpdateInstallFailure({ type: 'heldByLicense' }))],
  ])('stays quiet when the license stops the %s', async (phase, refuse) => {
    mocks.checkForUpdate.mockResolvedValueOnce({ kind: 'available', version: '0.70.0' })
    refuse()

    await checkForUpdates('poll')

    expect(updateState.status).toBe('idle')
    expect(updateState.failure).toBeNull()
    expect(lastReport()).toMatchObject({ outcome: 'blocked_by_license', failure: phase })
    expectNothingLoggedAsAProblem()
  })
})
