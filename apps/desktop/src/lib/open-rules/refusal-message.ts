/**
 * Words a refused rule save for the editor's inline note. The backend sends the typed
 * reason (`OpenRuleRefusal`); the copy lives here, ❌ never in Rust.
 */

import { tString } from '#lib/intl/messages.svelte.js'
import type { OpenRuleRefusal, OpenRuleView } from '#lib/tauri-commands/index.js'

/**
 * The sentence for `refusal`. `rules` is the list the editor last showed, so an
 * extension another rule holds can name that rule's app.
 */
export function refusalMessage(refusal: OpenRuleRefusal, rules: readonly OpenRuleView[]): string {
  switch (refusal.kind) {
    case 'noExtensions':
      return tString('settings.openRules.refusal.noExtensions')
    case 'badExtension':
      return tString('settings.openRules.refusal.badExtension', { extension: refusal.extension })
    case 'extensionTaken': {
      const owner = refusal.ruleIndex < rules.length ? rules[refusal.ruleIndex] : undefined
      return owner === undefined
        ? tString('settings.openRules.refusal.extensionTakenNoApp', { extension: refusal.extension })
        : tString('settings.openRules.refusal.extensionTaken', {
            extension: refusal.extension,
            appName: owner.rule.app.displayName,
          })
    }
    case 'indexOutOfRange':
      return tString('settings.openRules.refusal.listChanged')
  }
}
