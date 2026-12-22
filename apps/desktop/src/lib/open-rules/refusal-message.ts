/**
 * Words a refused rule save for the editor's inline note. The backend sends the typed
 * reason (`OpenRuleRefusal`); the copy lives here, ❌ never in Rust.
 */

import { tString } from '#lib/intl/messages.svelte.js'
import type { OpenRuleRefusal } from '#lib/tauri-commands/index.js'

/** The sentence for `refusal`. */
export function refusalMessage(refusal: OpenRuleRefusal): string {
  switch (refusal.kind) {
    case 'noExtensions':
      return tString('settings.openRules.refusal.noExtensions')
    case 'badExtension':
      return tString('settings.openRules.refusal.badExtension', { extension: refusal.extension })
    case 'extensionTaken':
      return tString('settings.openRules.refusal.extensionTaken', { extension: refusal.extension })
    case 'indexOutOfRange':
      return tString('settings.openRules.refusal.listChanged')
    case 'noApp':
      return tString('settings.openRules.refusal.noApp')
  }
}

/** Whether changing the typed extensions answers `refusal`, so the note belongs to that field. */
export function refusalIsAboutExtensions(refusal: OpenRuleRefusal): boolean {
  return refusal.kind !== 'indexOutOfRange' && refusal.kind !== 'noApp'
}
