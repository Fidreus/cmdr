/**
 * How the Change attributes dialog reads its selection: a function from a request id to the
 * overview, so the dialog owns WHEN it reads (on mount, cancelled on close) and its opener owns
 * WHAT (the pane's press). The opener binds a pane's press with `overviewReadForPress`.
 */

import { getAttributesSummary, type AttributesSummaryAnswer } from '#lib/tauri-commands/index.js'
import {
  readCursorRow,
  readPressedRows,
  type PressedPane,
  type PressedRows,
} from '#lib/file-explorer/pane/listing/pressed-rows.js'

/**
 * The read's answer: the overview or why there's none (`read` / `failed`), the pane's rows not
 * settling in time (`unsettled`), or nothing to act on (`nothing`: the cursor on `..`).
 */
export type OverviewAnswer = AttributesSummaryAnswer | { kind: 'unsettled' } | { kind: 'nothing' }

/** Reads the selection's overview; `requestId` names it for `cancelAttributesSummary`. */
export type OverviewRead = (requestId: string) => Promise<OverviewAnswer>

/**
 * Which rows a press is about: `press`, the pane's selection, else its cursor row; `cursor`, the
 * cursor row alone, whatever is selected (a press about one item, like the "Tell me about this"
 * card's Permissions line).
 */
export type PressScope = 'press' | 'cursor'

/**
 * The read for a press on `pane` on `volumeId`, through the busy-folder-tolerant
 * `readPressedRows` (or `readCursorRow` for `scope: 'cursor'`). The dialog words a refusal
 * itself, so nothing is announced.
 */
export function overviewReadForPress(
  pane: PressedPane,
  volumeId: string,
  includeHidden: boolean,
  scope: PressScope = 'press',
): OverviewRead {
  return async (requestId) => {
    const read = ({ listingId, backendRows, expectedSequence }: PressedRows) =>
      getAttributesSummary(listingId, includeHidden, backendRows, expectedSequence, volumeId, requestId)
    const pressed =
      scope === 'cursor'
        ? await readCursorRow(pane, read, { announce: false })
        : await readPressedRows(pane, read, { cursorFallback: true, announce: false })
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
