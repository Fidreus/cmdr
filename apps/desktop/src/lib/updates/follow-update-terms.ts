/**
 * What the main window does when the license's updates changed, in whichever window or on the server
 * (`onUpdateTermsChanged`). `DETAILS.md` § Held by the license.
 */

import { getSetting } from '#lib/settings/settings-store.js'
import { dropOutdatedUpdateQuestion } from './update-question.svelte'
import { checkForUpdates, updateState } from './updater.svelte'

/**
 * A choice acts right away: an update goes on, or stops waiting. A renewal takes the sentence about the old end down, and
 * brings the update as any background check would.
 */
export function followUpdateTerms(chosen: boolean): void {
  dropOutdatedUpdateQuestion()
  if (chosen) {
    void checkForUpdates('license_choice')
    return
  }
  if (updateState.license === null) return
  updateState.license = null
  updateState.previousVersion = null
  if (getSetting('updates.autoCheck')) void checkForUpdates('poll')
}
