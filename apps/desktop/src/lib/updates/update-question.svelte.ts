/**
 * The question about a new version the license doesn't include: when it opens, and what an answer does. The backend
 * decides whether to ask (`ask` on the check's outcome: once per version, `src-tauri/src/licensing/DETAILS.md` §
 * Update window); this keeps it off the onboarding's screen and says when it was shown.
 */

import { chooseUpdates, markUpdateQuestionShown, type UpdateChoice } from '#lib/tauri-commands/index.js'
import { getAppLogger } from '#lib/logging/logger.js'
import type { LicenseHold } from './update-state.svelte'

const log = getAppLogger('updater')

/** The dialog is up exactly while `hold` isn't null. The main layout mounts it. */
export const updateQuestion = $state<{ hold: LicenseHold | null }>({ hold: null })

/** One that came while onboarding owned the screen. */
let pending: LicenseHold | null = null

export function raiseUpdateQuestion(hold: LicenseHold, screenFree: boolean): void {
  if (!screenFree) {
    pending = hold
    return
  }
  pending = null
  updateQuestion.hold = hold
  markUpdateQuestionShown(hold.available).catch((error: unknown) => {
    log.warn("Couldn't note that the update question was shown: {error}", { error })
  })
}

/** Opens what onboarding held back. The updater calls it once the screen is free. */
export function flushPendingUpdateQuestion(): void {
  if (pending !== null) raiseUpdateQuestion(pending, true)
}

/** Closes it without an answer: everything goes on as it was, and it doesn't come back for this version. */
export function dismissUpdateQuestion(): void {
  updateQuestion.hold = null
}

/**
 * The license's updates changed elsewhere (an answer in Settings, a renewal), so a question about how they were is moot,
 * open or waiting. The next check asks again if there's still something to ask.
 */
export function dropOutdatedUpdateQuestion(): void {
  pending = null
  updateQuestion.hold = null
}

/** The answer. The backend tells every window, and the main one then checks for updates. */
export async function answerUpdateQuestion(choice: UpdateChoice): Promise<void> {
  updateQuestion.hold = null
  try {
    await chooseUpdates(choice)
  } catch (error) {
    log.error("Couldn't save the choice about updates: {error}", { error })
  }
}

/** Test-only hook: forget the question on screen and the held one. */
export function _resetUpdateQuestionForTest(): void {
  pending = null
  updateQuestion.hold = null
}
