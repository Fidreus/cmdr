/**
 * The toast for the context menu's "Cmdr rule for .ext files". The click lands on the native
 * menu, which Rust handles end to end (`menu/open_with/platform/macos_always.rs`), so the frontend only
 * hears `open-rule-set-by-menu`: the extension, and the app now opening it (`null`: the rule
 * was stopped). One toast id, so a second pick replaces the first. Mounted from
 * `routes/(main)/window-services.ts`.
 */

import { type UnlistenFn } from '@tauri-apps/api/event'
import { addToast } from '#lib/ui/toast/index.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { onOpenRuleSetByMenu } from '#lib/tauri-commands/index.js'
import type { OpenRuleSetByMenu } from '#lib/ipc/bindings.js'
import OpenRuleSetToastContent from './OpenRuleSetToastContent.svelte'

export const OPEN_RULE_SET_TOAST_ID = 'open-rule-set-by-menu'

/** Long enough to read one sentence and reach for Settings. */
const NOTICE_TIMEOUT_MS = 8000

/** Mounts the listener. Returns its unsubscribe. */
export async function startOpenRuleSetBridge(): Promise<UnlistenFn> {
  return onOpenRuleSetByMenu(raiseRuleSetToast)
}

/** The sentence the toast says. */
export function ruleSetMessage({ extension, appName }: OpenRuleSetByMenu): string {
  return appName === null
    ? tString('fileExplorer.open.ruleSet.stopped', { extension })
    : tString('fileExplorer.open.ruleSet.message', { extension, appName })
}

function raiseRuleSetToast(payload: OpenRuleSetByMenu): void {
  addToast(OpenRuleSetToastContent, {
    id: OPEN_RULE_SET_TOAST_ID,
    level: 'info',
    timeoutMs: NOTICE_TIMEOUT_MS,
    props: { message: ruleSetMessage(payload) },
  })
}
