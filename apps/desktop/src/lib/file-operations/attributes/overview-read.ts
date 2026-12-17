/**
 * How the Change attributes dialog reads its selection: a function from a request id to the
 * overview, so the dialog owns WHEN it reads (on mount, cancelled on close) and its opener owns
 * WHAT (the pane's press). The opener binds a pane's press with `overviewReadForPress`.
 */

import { getAttributesSummary, type AttributesSummaryAnswer } from '#lib/tauri-commands/index.js'
import { readPressedRows, type PressedPane } from '#lib/file-explorer/pane/listing/pressed-rows.js'

/**
 * The read's answer: the overview or why there's none (`read` / `failed`), the pane's rows not
 * settling in time (`unsettled`), or nothing to act on (`nothing`: the cursor on `..`).
 */
export type OverviewAnswer = AttributesSummaryAnswer | { kind: 'unsettled' } | { kind: 'nothing' }

/** Reads the selection's overview; `requestId` names it for `cancelAttributesSummary`. */
export type OverviewRead = (requestId: string) => Promise<OverviewAnswer>

/**
 * The read for a press on `pane` (its selection, else its cursor row) on `volumeId`, through the
 * busy-folder-tolerant `readPressedRows`. The dialog words a refusal itself, so nothing is
 * announced.
 *
 * @public The Change attributes command opens the dialog with it.
 */
export function overviewReadForPress(pane: PressedPane, volumeId: string, includeHidden: boolean): OverviewRead {
  return async (requestId) => {
    const pressed = await readPressedRows(
      pane,
      ({ listingId, backendRows, expectedSequence }) =>
        getAttributesSummary(listingId, includeHidden, backendRows, expectedSequence, volumeId, requestId),
      { cursorFallback: true, announce: false },
    )
    switch (pressed.kind) {
      case 'read':
        return pressed.value
      case 'refused':
        return { kind: 'unsettled' }
      case 'none':
        return { kind: 'nothing' }
    }
  }
}
