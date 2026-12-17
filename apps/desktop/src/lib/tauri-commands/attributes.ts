// Change attributes: the dialog's read of the selection and the operation's start, typed wrappers around the Rust backend.

import { commands } from '#lib/ipc/bindings.js'
import type {
  AttributeChangeRequest,
  AttributesOverview,
  AttributesSummaryError,
  Initiator,
  WriteOperationStartResult,
} from '#lib/ipc/bindings.js'
import { throwListingLookupError } from './listing-gone'
import { throwIpcError } from './ipc-types'

/** Why the read gave no overview, minus the listing's refusal, which is thrown (see below). */
export type AttributesReadFailure = Exclude<AttributesSummaryError, { type: 'listing' }>

/** The dialog's read: the overview, or why there's none. */
export type AttributesSummaryAnswer =
  | { kind: 'read'; overview: AttributesOverview }
  | { kind: 'failed'; failure: AttributesReadFailure }

/**
 * The Change attributes dialog's summary of `backendRows` (read at `expectedSequence`) on
 * `volumeId`: the selected items' attributes, folded in Rust. `requestId` names the read for
 * `cancelAttributesSummary`.
 *
 * The listing's own refusal (`changed`, `gone`) is THROWN as a `ListingLookupFailure`, so a press
 * read through `readPressedRows` waits out a busy folder and asks again, as every pressed read does.
 */
export async function getAttributesSummary(
  listingId: string,
  includeHidden: boolean,
  backendRows: number[],
  expectedSequence: number,
  volumeId: string,
  requestId: string,
): Promise<AttributesSummaryAnswer> {
  const selection = { kind: 'rows' as const, indices: backendRows }
  const res = await commands.getAttributesSummary(
    listingId,
    includeHidden,
    selection,
    expectedSequence,
    volumeId,
    requestId,
  )
  if (res.status === 'ok') return { kind: 'read', overview: res.data }
  if (res.error.type === 'listing') throwListingLookupError(res.error.error)
  return { kind: 'failed', failure: res.error }
}

/** Stops the read `requestId` (the dialog closed). A read that already ended is a no-op. */
export async function cancelAttributesSummary(requestId: string): Promise<void> {
  await commands.cancelAttributesSummary(requestId)
}

/**
 * Starts a Change attributes operation: `request` (only what the person touched) on `sources` on
 * `volumeId`. Rejects with the typed `WriteOperationError` when nothing can start (a selection
 * where nothing can change, an unregistered volume), as every operation start does.
 */
export async function changeAttributes(
  volumeId: string,
  sources: string[],
  request: AttributeChangeRequest,
  progressIntervalMs: number,
  initiator: Initiator,
): Promise<WriteOperationStartResult> {
  const res = await commands.changeAttributes(volumeId, sources, request, progressIntervalMs, initiator)
  if (res.status === 'error') throwIpcError(res.error)
  return res.data
}
