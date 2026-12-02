// Selection dialog IPC commands: typed wrappers around the Rust backend.

import { commands } from '#lib/ipc/bindings.js'
import { throwIpcError, unwrapVoidIpc } from './ipc-types'
import type { SelectionHistoryEntry, SelectionTranslateResult } from '#lib/ipc/bindings.js'

/**
 * Translates a natural-language selection request into a glob/regex plus optional
 * size, date, and type filters. Cloud-only: the backend rejects the call when the AI
 * provider isn't `cloud` (small local models can't reliably handle a 200+-name
 * folder sample plus the structured prompt).
 *
 * `currentType` is the dialog's `Files | Folders | Both` toggle as context (`true` = folders,
 * `false` = files, `null` = both). The AI may set the type or leave it; when it returns nothing,
 * the caller keeps the user's choice (see `applyTypeFromAi`).
 */
export async function translateSelectionQuery(
  prompt: string,
  sampleNames: string[],
  currentType: boolean | null = null,
): Promise<SelectionTranslateResult> {
  const res = await commands.translateSelectionQuery(prompt, sampleNames, currentType)
  if (res.status === 'error') throwIpcError(res.error)
  return res.data
}

/** Returns the persisted recent-selections entries (newest first). `limit = null` returns all. */
export async function getRecentSelections(limit: number | null = null): Promise<SelectionHistoryEntry[]> {
  return commands.getRecentSelections(limit)
}

/** Adds an entry to the recent-selections store. The backend dedupes by canonical key and caps. */
export async function addRecentSelection(entry: SelectionHistoryEntry, maxCount: number | null = null): Promise<void> {
  const res = await commands.addRecentSelection(entry, maxCount)
  if (res.status === 'error') throwIpcError(res.error)
}

/** Removes a single recent-selection entry by id. No-op if the id isn't present. */
export const removeRecentSelection = unwrapVoidIpc(() => commands.removeRecentSelection)

/** Clears every recent-selection entry. */
export const clearRecentSelections = unwrapVoidIpc(() => commands.clearRecentSelections)

/** Live-applies a new `selection.recentSelections.maxCount` cap. */
export const applyRecentSelectionsMaxCount = unwrapVoidIpc(() => commands.applyRecentSelectionsMaxCount)
