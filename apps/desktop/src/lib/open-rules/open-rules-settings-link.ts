/**
 * The way back to the open-with rules in Settings: the card's DOM anchor and the deep
 * link every rules toast uses.
 *
 * The card isn't a registry setting (the rules live in the backend's own file), so it
 * has no `settingAnchorId`; it carries this id on its `SectionCard`, like the
 * "Show in Finder" card (`#lib/reveal/reveal-settings-link.ts`).
 */

import { openSettingsWindow, type SettingsSurface } from '#lib/settings/settings-window.js'
import { getAppLogger } from '#lib/logging/logger.js'

const log = getAppLogger('settings')

/** The rules card's DOM id, which the deep link scrolls to. */
export const OPEN_RULES_ANCHOR_ID = 'settings-open-rules'

/** Where the card lives: Settings > Behavior > Navigation & file ops. */
const OPEN_RULES_SECTION = ['Behavior', 'Navigation & file ops']

/**
 * Opens Settings at the rules card. Swallows a failure into a log line: a window that
 * won't open is not worth throwing out of a toast button.
 */
export async function openSettingsToOpenRules(surface: SettingsSurface): Promise<void> {
  try {
    await openSettingsWindow(surface, OPEN_RULES_SECTION, OPEN_RULES_ANCHOR_ID)
  } catch (err) {
    log.warn('Failed to open Settings at the open-with rules: {err}', { err })
  }
}
