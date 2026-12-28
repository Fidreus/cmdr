/**
 * What the update flow does when the license doesn't include the new version. The backend decides, and whether to ask;
 * these pin that nothing installs, that the question opens once, and that the words are honest.
 */

import { beforeEach, describe, expect, it, vi } from 'vitest'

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
  logger: { debug: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn() },
}))

vi.mock('#lib/tauri-commands/index.js', () => ({
  checkForUpdate: mocks.checkForUpdate,
  downloadUpdate: mocks.downloadUpdate,
  installUpdate: mocks.installUpdate,
  updateWriteBlocker: vi.fn(() => Promise.resolve(null)),
  updateCheckDueIn: vi.fn(() => Promise.resolve(null)),
  recordUpdateCheck: vi.fn(() => Promise.resolve()),
  trackEvent: mocks.trackEvent,
  chooseUpdates: mocks.chooseUpdates,
  markUpdateQuestionShown: mocks.markUpdateQuestionShown,
}))
vi.mock('#lib/ui/toast/index.js', () => ({ addToast: mocks.addToast, dismissToast: mocks.dismissToast }))
vi.mock('#lib/settings/settings-store.js', () => ({
  getSetting: vi.fn((id: string) => (id === 'onboarding.completed' ? mocks.onboarded : false)),
  setSetting: vi.fn(),
  forceSave: vi.fn(() => Promise.resolve(true)),
  onSpecificSettingChange: vi.fn(() => () => {}),
}))
vi.mock('@tauri-apps/api/app', () => ({ getVersion: vi.fn(() => Promise.resolve('0.69.0')) }))
vi.mock('#lib/logging/logger.js', () => ({ getAppLogger: () => mocks.logger }))

import {
  _resetUpdaterStateForTest,
  checkForUpdates,
  notifyOnboardingComplete,
  startUpdateChecker,
  updateState,
} from './updater.svelte'
import {
  answerUpdateQuestion,
  dismissUpdateQuestion,
  dropOutdatedUpdateQuestion,
  updateQuestion,
} from './update-question.svelte'
import { formatUpdateStatus } from './update-status-text'
import { UpdateDownloadFailure } from './update-download-failure'
import { UpdateInstallFailure } from './update-install-failure'
import type { LicenseHold } from './update-state.svelte'

const HOLD: LicenseHold = {
  kind: 'heldByLicense',
  available: '0.70.0',
  lastDay: '2027-10-21',
  reason: 'awaitingChoice',
  managed: false,
  ask: true,
  stagedWithdrawn: false,
}

function lastReport(): Record<string, string> | undefined {
  return mocks.trackEvent.mock.calls.at(-1)?.[1] as Record<string, string> | undefined
}

function expectNothingLoggedAsAProblem(): void {
  expect(mocks.logger.warn).not.toHaveBeenCalled()
  expect(mocks.logger.error).not.toHaveBeenCalled()
}

beforeEach(() => {
  _resetUpdaterStateForTest()
  vi.clearAllMocks()
  mocks.onboarded = true
  startUpdateChecker()()
})

describe('a version the license doesn’t include', () => {
  it('installs nothing, asks, and says it was asked', async () => {
    mocks.checkForUpdate.mockResolvedValueOnce(HOLD)

    await checkForUpdates('poll')

    expect(mocks.downloadUpdate).not.toHaveBeenCalled()
    expect(updateState.status).toBe('idle')
    expect(updateQuestion.hold).toEqual(HOLD)
    expect(mocks.markUpdateQuestionShown).toHaveBeenCalledExactlyOnceWith('0.70.0')
    expect(lastReport()).toEqual({
      trigger: 'poll',
      outcome: 'held_by_license',
      failure: 'none',
      staged_version: 'none',
    })
    expectNothingLoggedAsAProblem()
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

    expect(updateQuestion.hold).toEqual(HOLD)
    expect(mocks.markUpdateQuestionShown).toHaveBeenCalledOnce()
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
    dismissUpdateQuestion()
    expect(updateQuestion.hold).toBeNull()
    expect(mocks.chooseUpdates).not.toHaveBeenCalled()

    await checkForUpdates('poll')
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
