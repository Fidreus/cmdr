/**
 * How the Change attributes dialog reads its selection: a function from a request id to the
 * overview, so the dialog owns WHEN it reads (on mount, cancelled on close) and its opener owns
 * WHAT (the pane's press). The opener binds a pane's press with `overviewReadForPress`.
 */

import {
  asListingLookupError,
  getAttributesSummary,
  getDeleteSelection,
  type AttributesSummaryAnswer,
} from '#lib/tauri-commands/index.js'
import {
  readCursorRow,
  readPressedRows,
  type PressedPane,
  type PressedRead,
  type PressedRows,
} from '#lib/file-explorer/pane/listing/pressed-rows.js'

/**
 * The read's answer: the overview or why there's none (`read` / `failed`), the pane's rows not
 * settling in time (`unsettled`), or the press's files no longer being the pane's (`nothing`: the
 * selection was cleared or the cursor moved on, in a folder that changed meanwhile).
 */
export type OverviewAnswer = AttributesSummaryAnswer | { kind: 'unsettled' } | { kind: 'nothing' }

/** Reads the selection's overview; `requestId` names it for `cancelAttributesSummary`. */
export type OverviewRead = (requestId: string) => Promise<OverviewAnswer>

/** What the opener read, so the overview describes the files the change goes to. */
export interface OpenedPress {
  /** The rows it read, at the revision it read them. */
  rows: PressedRows
  /** Whether those rows were the pane's selection, or its cursor row alone. */
  onSelection: boolean
  /** The files on them, which the change goes to. */
  paths: string[]
}

/**
 * The read for a press on `pane` on `volumeId`: the very rows the opener read, wherever the cursor
 * and the selection went since. Only once the listing has moved past that revision does it read the
 * pane's rows again, through the busy-folder-tolerant `readPressedRows` / `readCursorRow`. A cleared
 * selection, or a cursor on another file, then answers `nothing`: the change still goes to the
 * opener's files, so another file mustn't stand in for them. The dialog words a refusal itself, so
 * nothing is announced.
 */
export function overviewReadForPress(
  pane: PressedPane,
  volumeId: string,
  includeHidden: boolean,
  opened: OpenedPress,
): OverviewRead {
  return async (requestId) => {
    const read = ({ listingId, backendRows, expectedSequence }: PressedRows) =>
      getAttributesSummary(listingId, includeHidden, backendRows, expectedSequence, volumeId, requestId)
    const readIfSameFile = async (rows: PressedRows): Promise<OverviewAnswer> => {
      // Both reads hold the listing to one revision, so the row can't change files in between.
      const { paths } = await getDeleteSelection(
        rows.listingId,
        includeHidden,
        rows.backendRows,
        rows.expectedSequence,
        0,
      )
      return paths[0] === opened.paths[0] ? read(rows) : { kind: 'nothing' }
    }
    try {
      return await read(opened.rows)
    } catch (error) {
      const refusal = asListingLookupError(error)
      if (!refusal) throw error
      if (refusal.type === 'gone') return { kind: 'unsettled' }
    }
    const pressed: PressedRead<OverviewAnswer> = opened.onSelection
      ? await readPressedRows(pane, read, { cursorFallback: false, announce: false })
      : await readCursorRow(pane, readIfSameFile, { announce: false })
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
