/**
 * Opens a Multi-rename session across a folder that's still changing. `selectionChanged` means
 * the backend's rows moved past the pane's for a moment, so this waits it out the way
 * `readPressedRows` does for F5 and F6, instead of turning the press into a toast.
 */

import { PRESS_RETRY_MS, ROW_SETTLE_BUDGET_MS } from '#lib/file-explorer/pane/listing/pressed-rows.js'
import type { MultiRenameSelection } from '#lib/file-explorer/pane/pane-commands.js'
import type { WaitingPress } from '#lib/file-explorer/pane/file-operations/pending-press-keys.js'
import type { MultiRenameResult } from '#lib/tauri-commands/index.js'

/**
 * Re-reads the target for each attempt, since the pane carries its selection through every diff.
 * `null` when there's nothing to open, which the target's resolver has already said. A different
 * listing ends the wait: the press was about the folder it left.
 */
export async function openSettled<T>(
  resolveTarget: () => MultiRenameSelection | null,
  open: (target: MultiRenameSelection) => Promise<MultiRenameResult<T>>,
): Promise<MultiRenameResult<T> | null> {
  const deadline = Date.now() + ROW_SETTLE_BUDGET_MS
  let target = resolveTarget()
  if (!target) return null
  const listingId = target.listingId
  for (;;) {
    const opened = await open(target)
    const stale = !opened.ok && opened.error.type === 'selectionChanged'
    if (!stale || Date.now() + PRESS_RETRY_MS > deadline) return opened
    await new Promise((resolve) => setTimeout(resolve, PRESS_RETRY_MS))
    target = resolveTarget()
    if (!target) return null
    if (target.listingId !== listingId) return opened
  }
}

/**
 * {@link openSettled} for a press someone may take back while it waits (Escape), or that another
 * dialog may overtake: then it gives the session it opened back through `end`, and answers `null`.
 */
export async function openForPress<T>(
  waiting: WaitingPress,
  resolveTarget: () => MultiRenameSelection | null,
  open: (target: MultiRenameSelection) => Promise<MultiRenameResult<T>>,
  end: (value: T) => void,
): Promise<MultiRenameResult<T> | null> {
  const opened = await openSettled(resolveTarget, open)
  if (opened === null) return null
  if (!opened.ok) return waiting.isCalledOff() ? null : opened
  if (waiting.goOn()) return opened
  end(opened.value)
  return null
}
