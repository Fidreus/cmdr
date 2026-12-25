/**
 * View in app (⌥F3): show a file in the app a Cmdr rule names for viewing its type.
 *
 * Rust knows the rules, so it's asked first and launches nothing where no rule names a View app
 * (`noViewRule`). Then this does exactly what Open in app (⇧⏎) does, refusals included: the
 * rule's Open app, else the default one. A folder skips the question, since rules name files.
 *
 * With a View app, a file inside an archive goes over as a read-only copy, the way "Open with"
 * sends one; `open-with-copy-bridge.ts` says how that went, and asks for a locked archive's
 * password. When the app is gone, nothing opens and the toast's button runs Open in app.
 */

import { defaultAppName, viewInApp } from '#lib/tauri-commands/index.js'
import type { ViewInAppOutcome } from '#lib/ipc/bindings.js'
import { explainRefusal, openWithDefaultAppOrExplain, type DefaultAppOpenOutcome } from './default-app-open'
import { announceOpeningUnnamed, copyReportCount, type OpenableEntry } from './opening-toast'

/**
 * How long the launch runs before it shows "Opening…". A file with no View app is answered well
 * inside it, so it shows Open in app's own toast alone, which names the app.
 */
export const VIEW_STALL_TOAST_MS = 300

/** Where the row lives: its volume, and the pane listing it's in (`null` for a search result). */
export interface ViewInAppSource {
  volumeId: string
  listingId: string | null
}

/** Never throws: every outcome the user should hear about becomes a toast. */
export async function viewInAppOrOpen(
  { volumeId, listingId }: ViewInAppSource,
  entry: OpenableEntry,
): Promise<DefaultAppOpenOutcome> {
  const openInApp = (): Promise<DefaultAppOpenOutcome> => openWithDefaultAppOrExplain(volumeId, entry)
  if (entry.isDirectory) return openInApp()

  const reportsBefore = copyReportCount()
  const stalled = setTimeout(() => {
    announceOpeningUnnamed(entry)
  }, VIEW_STALL_TOAST_MS)
  let outcome: ViewInAppOutcome
  try {
    outcome = await viewInApp(entry.path, volumeId, listingId)
  } catch (error) {
    clearTimeout(stalled)
    return explainRefusal(entry, error, {
      message: 'fileExplorer.open.ruleAppMissing.viewMessage',
      otherAppName: () => defaultAppName(entry.path, { ignoreRules: false }),
      openOtherwise: () => void openInApp(),
    })
  }
  clearTimeout(stalled)
  if (outcome === 'noViewRule') return openInApp()
  // A copy's outcome can be on screen already, and one that comes later takes this toast down.
  if (copyReportCount() === reportsBefore) announceOpeningUnnamed(entry)
  return 'opened'
}
