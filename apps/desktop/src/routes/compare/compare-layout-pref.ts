/**
 * The compare window's one persisted choice: whether it opens in the aligned layout ("Align
 * changes", `compare.alignChanges`, default `COMPARE_ALIGN_CHANGES_DEFAULT`).
 *
 * The compare window is a restricted window (no store capability, `lib/settings/DETAILS.md` §
 * Restricted-window mode): it reads the backend's settings snapshot and persists only the typed
 * allowlist. Until Rust carries `compare.alignChanges` in both (`RestrictedWindowSettings` and
 * `RestrictedWindowPersistableSetting`, plus `RESTRICTED_PERSISTABLE_SETTINGS`), the read answers
 * the default and the write lasts for this window only. Nothing here changes when they land.
 */
import { getSetting, setSetting } from '#lib/settings/index.js'

export function readAlignChanges(): boolean {
  return getSetting('compare.alignChanges')
}

export function writeAlignChanges(on: boolean): void {
  setSetting('compare.alignChanges', on)
}
