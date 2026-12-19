/**
 * Carries the three `behavior.archiveExtensions.*` settings to what reads them: the Enter policy's
 * row lists and the archive boundary checks in this window (`followArchiveExtensionSettings`), and
 * the backend (`pushArchiveExtensionsToBackend`, from the main window's settings applier).
 *
 * Every window follows, not just the main one: the Settings window names each row's extensions in
 * its descriptions and search terms, and a list edit there has to show at once.
 */

import {
  ARCHIVE_FORMAT_KEYS,
  toOverrides,
  type ArchiveFormatKey,
  type DeltasByRow,
} from '#lib/file-explorer/pane/opening/archive-extension-lists.js'
import { applyArchiveExtensionDeltas } from '#lib/file-explorer/pane/opening/archive-extension-state.svelte.js'
import { getAppLogger } from '#lib/logging/logger.js'
import { setArchiveExtensions } from '#lib/tauri-commands/index.js'
import { getSetting, onSpecificSettingChange } from './settings-store'
import { clearSearchIndex } from './settings-search'

const log = getAppLogger('archive-extensions')

/** The setting holding one row's edits. */
export type ArchiveExtensionsSettingId = `behavior.archiveExtensions.${ArchiveFormatKey}`

export const ARCHIVE_EXTENSIONS_SETTING_IDS: Readonly<Record<ArchiveFormatKey, ArchiveExtensionsSettingId>> = {
  zip: 'behavior.archiveExtensions.zip',
  ooxml: 'behavior.archiveExtensions.ooxml',
  bundle: 'behavior.archiveExtensions.bundle',
}

/** The three rows' stored edits, read fresh. */
export function readArchiveExtensionDeltas(): DeltasByRow {
  return {
    zip: getSetting(ARCHIVE_EXTENSIONS_SETTING_IDS.zip),
    ooxml: getSetting(ARCHIVE_EXTENSIONS_SETTING_IDS.ooxml),
    bundle: getSetting(ARCHIVE_EXTENSIONS_SETTING_IDS.bundle),
  }
}

let following = false

/**
 * Applies the stored lists in this window now and after every change. Idempotent, and lives as
 * long as the window. A change also clears the Settings search index, whose terms name the lists.
 */
export function followArchiveExtensionSettings(): void {
  if (following) return
  following = true
  applyArchiveExtensionDeltas(readArchiveExtensionDeltas())
  for (const row of ARCHIVE_FORMAT_KEYS) {
    onSpecificSettingChange(ARCHIVE_EXTENSIONS_SETTING_IDS[row], () => {
      applyArchiveExtensionDeltas(readArchiveExtensionDeltas())
      clearSearchIndex()
    })
  }
}

/** The push running now (or the last one), which the next waits behind. */
let lastPush: Promise<void> = Promise.resolve()
/** A push waiting for `lastPush`, which every call made meanwhile joins. */
let waitingPush: Promise<void> | null = null

/**
 * Tells the backend the archive rows' edits, read fresh when the push STARTS (the bundle row never
 * reaches it). The main window's settings applier calls it at startup and on each change. Pushes
 * run one at a time, in order, and the calls that pile up behind a running one share ONE push that
 * carries the final fold: one blur saving two rows makes two calls, and two overlapping IPC calls
 * could land in either order, leaving the backend on the older fold. Never throws: a push the
 * backend refuses is logged, and the startup pushes after this one still run.
 */
export function pushArchiveExtensionsToBackend(): Promise<void> {
  if (waitingPush !== null) return waitingPush
  const push = lastPush.then(async () => {
    waitingPush = null
    try {
      await setArchiveExtensions(toOverrides(readArchiveExtensionDeltas()))
    } catch (error) {
      log.warn('Couldn’t push the archive extension lists to the backend: {error}', { error })
    }
  })
  waitingPush = push
  lastPush = push
  return push
}

/** Lets the next `followArchiveExtensionSettings` subscribe again. For tests. */
export function resetArchiveExtensionSyncForTests(): void {
  following = false
  lastPush = Promise.resolve()
  waitingPush = null
}
