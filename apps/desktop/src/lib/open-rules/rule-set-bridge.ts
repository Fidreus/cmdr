/**
 * The toast for the context menu's "Cmdr rule for .ext files". The click lands on the native
 * menu, which Rust handles end to end (`menu/open_with/platform/macos_always.rs`), so the frontend only
 * hears `open-rule-set-by-menu`: the extension, and the app now opening it (`null`: the rule
 * was stopped). One toast id, so a second pick replaces the first. Mounted from
 * `routes/(main)/window-services.ts`.
 *
 * On a type whose Enter browses (`.zip` set to Browse), the rule doesn't reach Enter, so the
 * toast names the key that does open it (`enter-browses.ts`).
 */

import { type UnlistenFn } from '@tauri-apps/api/event'
import { addToast } from '#lib/ui/toast/index.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { onOpenRuleSetByMenu } from '#lib/tauri-commands/index.js'
import type { OpenRuleSetByMenu } from '#lib/ipc/bindings.js'
import OpenRuleSetToastContent from './OpenRuleSetToastContent.svelte'
import { enterBrowsesExtension, openInAppShortcut } from './enter-browses'

export const OPEN_RULE_SET_TOAST_ID = 'open-rule-set-by-menu'

/** Long enough to read one sentence and reach for Settings. */
const NOTICE_TIMEOUT_MS = 8000

/** Mounts the listener. Returns its unsubscribe. */
export async function startOpenRuleSetBridge(): Promise<UnlistenFn> {
  return onOpenRuleSetByMenu(raiseRuleSetToast)
}

/** What Enter does on the rule's type, and the Open in app key (`undefined`: none runs it). */
export interface RuleSetEnterFacts {
  enterBrowses: boolean
  openKey: string | undefined
}

/** The sentence the toast says. */
export function ruleSetMessage({ extension, appName }: OpenRuleSetByMenu, enter: RuleSetEnterFacts): string {
  if (appName === null) return tString('fileExplorer.open.ruleSet.stopped', { extension })
  if (!enter.enterBrowses) return tString('fileExplorer.open.ruleSet.message', { extension, appName })
  return enter.openKey === undefined
    ? tString('fileExplorer.open.ruleSet.messageEnterBrowsesWithoutKey', { extension, appName })
    : tString('fileExplorer.open.ruleSet.messageEnterBrowses', { extension, appName, openKey: enter.openKey })
}

function raiseRuleSetToast(payload: OpenRuleSetByMenu): void {
  const enter = { enterBrowses: enterBrowsesExtension(payload.extension), openKey: openInAppShortcut() }
  addToast(OpenRuleSetToastContent, {
    id: OPEN_RULE_SET_TOAST_ID,
    level: 'info',
    timeoutMs: NOTICE_TIMEOUT_MS,
    props: { message: ruleSetMessage(payload, enter) },
  })
}
