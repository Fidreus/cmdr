/**
 * "Ask Finder to delete": the last way through when a cloud drive won't let Cmdr
 * move an item to the trash (cmdr-reports#164).
 *
 * macOS's File Provider refuses Cmdr's trash for items Cmdr didn't create. The
 * backend first tries its own routes (`crates/cmdr-operations/src/delete/trash/
 * routes.rs`); what still stays comes back as `finderMayTrash` paths. Asking
 * Finder raises macOS's one-time "Cmdr wants access to control Finder" prompt, so
 * it only ever runs from the person's own click, or once they ticked "Always do
 * this" (`fileOperations.trashThroughFinder`).
 *
 * ❌ The copy never sends anyone off to Finder ("trash it in Finder"): Cmdr can do
 * it, and Finder is only how, at worst.
 */

import { hasCapability } from '#lib/platform/index.js'
import { getSetting, setSetting } from '#lib/settings/index.js'

export const TRASH_THROUGH_FINDER_SETTING = 'fileOperations.trashThroughFinder'

/** Whether a trash may ask Finder without asking the person first: their "Always do this". */
export function mayAskFinderUnprompted(): boolean {
  return hasCapability('askFinderToTrash') && getSetting(TRASH_THROUGH_FINDER_SETTING)
}

/** Whether a refusal offers "Ask Finder to delete": only for items Finder may still take. */
export function offersAskFinder(finderMayTrash: readonly string[] | null | undefined): boolean {
  return hasCapability('askFinderToTrash') && (finderMayTrash?.length ?? 0) > 0
}

/** The person's click: remembers "Always do this" when ticked. The caller starts the trash. */
export function rememberAskFinderAnswer(always: boolean): void {
  if (always) setSetting(TRASH_THROUGH_FINDER_SETTING, true)
}
