/**
 * The compare window's remembered choices: its four title-bar toggles, so the next compare opens
 * the way the last one was left. Hidden `kind: 'state'` settings (`lib/settings/definitions/viewer.ts`).
 *
 * The compare window is a restricted window (no store capability, `lib/settings/DETAILS.md` §
 * Restricted-window mode): it reads the backend's settings snapshot (`RestrictedWindowSettings`)
 * and persists through the typed allowlist (`RestrictedWindowPersistableSetting`, mirrored in
 * `RESTRICTED_PERSISTABLE_SETTINGS`), both of which carry these four ids.
 */
import { getSetting, setSetting } from '#lib/settings/index.js'
import type { SettingId } from '#lib/settings/types'
import type { CompareOption } from './compare-keyboard'

export type CompareOptions = Record<CompareOption, boolean>

const SETTING_OF = {
  ignoreWhitespace: 'compare.ignoreWhitespace',
  ignoreLineEndings: 'compare.ignoreLineEndings',
  showAll: 'compare.showAllLines',
  alignChanges: 'compare.alignChanges',
} as const satisfies Record<CompareOption, SettingId>

export function readCompareOptions(): CompareOptions {
  return {
    ignoreWhitespace: getSetting(SETTING_OF.ignoreWhitespace),
    ignoreLineEndings: getSetting(SETTING_OF.ignoreLineEndings),
    showAll: getSetting(SETTING_OF.showAll),
    alignChanges: getSetting(SETTING_OF.alignChanges),
  }
}

export function writeCompareOption(option: CompareOption, on: boolean): void {
  setSetting(SETTING_OF[option], on)
}
