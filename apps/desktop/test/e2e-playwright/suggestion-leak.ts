/**
 * The pending-suggestion leak: a test that stages an AI suggestion and leaves it waiting.
 *
 * A pending suggestion is app state no `ensureAppReady` touches, and it shows: the status
 * corner's suggestions badge (`#lib/suggested-ops/SuggestedOpsIndicator.svelte`) appears and
 * stays for every later spec on the shard. It once sat right over the main-menu button off
 * macOS with the menu bar hidden, so a later spec's real click on the button opened "AI
 * suggestions" instead: that's how `ask-cmdr-wake.spec.ts`'s staging test failed both
 * main-menu-button specs, and only in the full suite (#1596). The corner now sits before the
 * button (#1608), but a leaked badge still changes what every later spec's corner shows. The
 * global leak guard (`fixtures.ts`) lists what's pending after every test, names the test that
 * left it, and rejects it.
 */

import type { EvaluatablePage } from './app-death.js'

/** Each pending group's id and name, or `null` when the list can't be read. */
const LIST_PENDING = `window.__TAURI_INTERNALS__.invoke('suggested_ops_list').then(function (sweeps) {
  return sweeps.flatMap(function (sweep) {
    return sweep.groups.map(function (group) { return { groupId: group.groupId, displayName: group.displayName }; });
  });
}, function () { return null; })`

interface PendingGroup {
  groupId: number
  displayName: string
}

/**
 * The report for the pending groups a test left, or `null` when there's nothing to report:
 * none pending, or nothing readable (no page, or a store that didn't answer). A test that
 * killed the app has a louder failure of its own, and the guard mustn't mask it.
 */
export function suggestionLeakReport(pending: unknown): string | null {
  if (!Array.isArray(pending) || pending.length === 0) return null
  const names = pending.map((group: Partial<PendingGroup>) => JSON.stringify(group.displayName ?? '?')).join(', ')
  return (
    `Test left ${String(pending.length)} AI suggestion group(s) pending: ${names}. The status corner's ` +
    `suggestions badge then stays up for every later spec on the shard. Approve or reject what the ` +
    `test staged before it ends (\`rejectPendingSuggestions\`). The guard has rejected them for the next test.`
  )
}

/** Rejects every pending suggestion group through the review's own command, and returns what was pending. */
export async function rejectPendingSuggestions(tauriPage: EvaluatablePage): Promise<PendingGroup[] | null> {
  const pending = await tauriPage.evaluate<PendingGroup[] | null>(LIST_PENDING)
  if (!Array.isArray(pending)) return null
  for (const group of pending)
    await tauriPage.evaluate(
      `window.__TAURI_INTERNALS__.invoke('suggested_ops_reject', { groupId: ${String(group.groupId)} })`,
    )
  return pending
}

/** Reads what's pending, and when a test left suggestions waiting, rejects them and returns the report. */
export async function reportAndRejectPendingSuggestions(tauriPage: EvaluatablePage): Promise<string | null> {
  try {
    return suggestionLeakReport(await rejectPendingSuggestions(tauriPage))
  } catch {
    return null
  }
}
