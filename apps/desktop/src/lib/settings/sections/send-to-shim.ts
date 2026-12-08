// TEMPORARY SHIM for F2 (#772): stands in for `sendToList`, `sendToRemove`, and `onSendToChanged`
// from `#lib/tauri-commands/index.js` until F1's wrappers land. Delete this file then and import
// the real ones in `SendToCard.svelte` (and mock `#lib/tauri-commands/index.js` in its tests).
// It calls the contract's raw commands and event by name, so it is typed by hand, not generated.

import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import type { RuleApp } from '#lib/tauri-commands/index.js'

/** One remembered app, as Settings shows it. Mirrors the contract's `SendToView`. */
export interface SendToView {
  app: RuleApp
  /** The app's current path, `null` when it can't be found anymore. */
  resolvedPath: string | null
  /** A WebP data URL, or `null`. */
  icon: string | null
}

/** Every remembered app, most recently used first. `[]` when the call isn't there. */
export async function sendToList(): Promise<SendToView[]> {
  try {
    // eslint-disable-next-line cmdr/no-raw-tauri-invoke -- temporary shim until F1's typed binding lands
    return await invoke<SendToView[]>('send_to_list')
  } catch {
    return []
  }
}

/** Removes entry `index` and answers the list after. */
export async function sendToRemove(index: number): Promise<SendToView[]> {
  // eslint-disable-next-line cmdr/no-raw-tauri-invoke -- temporary shim until F1's typed binding lands
  return await invoke<SendToView[]>('send_to_remove', { index })
}

/** The whole new list after any change, from any window or the menu. */
export async function onSendToChanged(handler: (apps: SendToView[]) => void): Promise<UnlistenFn> {
  return await listen<{ apps: SendToView[] }>('send-to-changed', (event) => {
    handler(event.payload.apps)
  })
}
