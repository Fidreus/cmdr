/**
 * The question about a new version the license doesn't include: when it opens, and what an answer does. The backend
 * decides whether to ask (`ask` on the check's outcome: once per version, `src-tauri/src/licensing/DETAILS.md` §
 * Update window); this keeps it off the onboarding's screen and off any dialog, and says when it was shown.
 */

import { tick } from 'svelte'
import { chooseUpdates, markUpdateQuestionShown, type UpdateChoice } from '#lib/tauri-commands/index.js'
import { createWhenDialogsClear } from '#lib/file-explorer/pane/dialogs/when-dialogs-clear.svelte.js'
import { getAppLogger } from '#lib/logging/logger.js'
import { isAnySoftDialogOpen } from '#lib/ui/open-dialogs.svelte.js'
import { dismissToast } from '#lib/ui/toast/index.js'
import type { LicenseHold } from './update-state.svelte'

const log = getAppLogger('updater')

/** The dialog is up exactly while `hold` isn't null. The main layout mounts it. */
export const updateQuestion = $state<{ hold: LicenseHold | null }>({ hold: null })

/** How long the question has to stay up to count as asked. An Escape meant for the panes closes it sooner. */
export const QUESTION_SEEN_AFTER_MS = 1000

/** One that waits: for the onboarding to end, or for whatever is on screen to go. */
let pending: LicenseHold | null = null
let seenTimer: ReturnType<typeof setTimeout> | undefined

/** What's on screen that isn't a soft dialog: the command palette and the panes' own overlays. */
let overlayOpen: () => boolean = () => false

/** `+page.svelte` says what else is on screen; reactive, so the question notices when it goes. Returns the way out. */
export function watchOverlaysForUpdateQuestion(isOpen: () => boolean): () => void {
  overlayOpen = isOpen
  return () => {
    overlayOpen = () => false
  }
}

const isBusy = () => isAnySoftDialogOpen() || overlayOpen()
const whenDialogsClear = createWhenDialogsClear(isBusy)

export function raiseUpdateQuestion(hold: LicenseHold, screenFree: boolean): void {
  if (updateQuestion.hold !== null) {
    // Still up from before, so it's now about the newer version.
    show(hold)
    return
  }
  pending = hold
  if (screenFree) openOnceFree()
}

/** Opens the newest one, never over a dialog, a transfer's question included. */
function openOnceFree(): void {
  whenDialogsClear.run(() => {
    // Others wait for the same free moment, and theirs goes first: it holds up files, this can wait.
    void tick().then(() => {
      if (pending === null) return
      if (isBusy()) openOnceFree()
      else show(pending)
    })
  })
}

function show(hold: LicenseHold): void {
  pending = null
  updateQuestion.hold = hold
  // A manual check's toast points at the license settings for the very choice this offers.
  dismissToast('update-check')
  clearTimeout(seenTimer)
  seenTimer = setTimeout(() => {
    markUpdateQuestionShown(hold.available).catch((error: unknown) => {
      log.warn("Couldn't note that the update question was shown: {error}", { error })
    })
  }, QUESTION_SEEN_AFTER_MS)
}

function close(): void {
  clearTimeout(seenTimer)
  updateQuestion.hold = null
}

/** Opens what onboarding held back. The updater calls it once the screen is free. */
export function flushPendingUpdateQuestion(): void {
  if (pending !== null) openOnceFree()
}

/** Closes it without an answer: everything goes on as it was, and it doesn't come back for this version. */
export function dismissUpdateQuestion(): void {
  close()
}

/**
 * The license's updates changed elsewhere (an answer in Settings, a renewal), so a question about how they were is moot,
 * open or waiting. The next check asks again if there's still something to ask.
 */
export function dropOutdatedUpdateQuestion(): void {
  pending = null
  close()
}

/** The answer. The backend tells every window, and the main one then checks for updates. */
export async function answerUpdateQuestion(choice: UpdateChoice): Promise<void> {
  close()
  try {
    await chooseUpdates(choice)
  } catch (error) {
    log.error("Couldn't save the choice about updates: {error}", { error })
  }
}

/** Test-only hook: forget the question on screen and the held one. */
export function _resetUpdateQuestionForTest(): void {
  dropOutdatedUpdateQuestion()
}
