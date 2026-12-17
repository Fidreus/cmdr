/**
 * The Change attributes IPC wrappers: the read sends its rows as a `rows` selection and splits the
 * answer (overview, a typed failure, or a THROWN listing refusal a press waits out), the cancel
 * names its read, and the start returns the operation or rejects with the typed error.
 */

import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { AttributeChangeRequest, AttributesOverview } from '#lib/ipc/bindings.js'

const { getAttributesSummaryCmd, cancelAttributesSummaryCmd, changeAttributesCmd } = vi.hoisted(() => ({
  getAttributesSummaryCmd: vi.fn(),
  cancelAttributesSummaryCmd: vi.fn(),
  changeAttributesCmd: vi.fn(),
}))

vi.mock('#lib/ipc/bindings.js', () => ({
  commands: {
    getAttributesSummary: getAttributesSummaryCmd,
    cancelAttributesSummary: cancelAttributesSummaryCmd,
    changeAttributes: changeAttributesCmd,
  },
}))

import { cancelAttributesSummary, changeAttributes, getAttributesSummary } from './attributes'
import { asListingLookupError, onListingGone } from './listing-gone'

const overview = { onlyName: 'notes.txt' } as AttributesOverview

const change: AttributeChangeRequest = {
  modeOn: 0o100,
  modeOff: 0,
  flagsOn: [],
  flagsOff: ['hidden'],
  dosOn: [],
  dosOff: [],
  smartExecute: true,
  inside: null,
}

const read = () => getAttributesSummary('listing-1', true, [3, 7], 42, 'root', 'req-1')

beforeEach(() => {
  getAttributesSummaryCmd.mockReset()
  cancelAttributesSummaryCmd.mockReset()
  changeAttributesCmd.mockReset()
})

describe('getAttributesSummary', () => {
  it('sends the rows as a rows selection, with the sequence, volume, and request id', async () => {
    getAttributesSummaryCmd.mockResolvedValue({ status: 'ok', data: overview })
    await read()
    expect(getAttributesSummaryCmd).toHaveBeenCalledWith(
      'listing-1',
      true,
      { kind: 'rows', indices: [3, 7] },
      42,
      'root',
      'req-1',
    )
  })

  it('answers the overview it read', async () => {
    getAttributesSummaryCmd.mockResolvedValue({ status: 'ok', data: overview })
    expect(await read()).toEqual({ kind: 'read', overview })
  })

  it.each([
    { type: 'volumeGone' as const },
    { type: 'timedOut' as const },
    { type: 'cancelled' as const },
    { type: 'internal' as const, detail: 'task panicked' },
  ])('answers the $type failure as is, for the dialog to word', async (failure) => {
    getAttributesSummaryCmd.mockResolvedValue({ status: 'error', error: failure })
    expect(await read()).toEqual({ kind: 'failed', failure })
  })

  it('throws a changed listing as a typed refusal, so a press re-reads its rows', async () => {
    const refusal = { type: 'changed' as const, listingId: 'listing-1' }
    getAttributesSummaryCmd.mockResolvedValue({ status: 'error', error: { type: 'listing', error: refusal } })
    const caught = await read().catch((e: unknown) => e)
    expect(asListingLookupError(caught)).toEqual(refusal)
  })

  it('throws a gone listing and tells the listing-gone listeners', async () => {
    const heard: string[] = []
    const unsubscribe = onListingGone((id) => heard.push(id))
    const refusal = { type: 'gone' as const, listingId: 'listing-1' }
    getAttributesSummaryCmd.mockResolvedValue({ status: 'error', error: { type: 'listing', error: refusal } })
    const caught = await read().catch((e: unknown) => e)
    unsubscribe()
    expect(asListingLookupError(caught)).toEqual(refusal)
    expect(heard).toEqual(['listing-1'])
  })
})

describe('cancelAttributesSummary', () => {
  it('cancels the read it names', async () => {
    cancelAttributesSummaryCmd.mockResolvedValue(null)
    await cancelAttributesSummary('req-1')
    expect(cancelAttributesSummaryCmd).toHaveBeenCalledWith('req-1')
  })
})

describe('changeAttributes', () => {
  it('starts the operation with what the person touched and returns its start', async () => {
    const started = { operationId: 'op-1' }
    changeAttributesCmd.mockResolvedValue({ status: 'ok', data: started })
    const result = await changeAttributes('root', ['/Users/test_user_1/a.sh'], change, 200, 'user')
    expect(changeAttributesCmd).toHaveBeenCalledWith('root', ['/Users/test_user_1/a.sh'], change, 200, 'user')
    expect(result).toBe(started)
  })

  it('rejects with the typed start error, its fields kept', async () => {
    const refusal = { type: 'attributesUnavailable', reason: 'readOnlyVolume' }
    changeAttributesCmd.mockResolvedValue({ status: 'error', error: refusal })
    const caught = await changeAttributes('root', ['/x'], change, 200, 'user').catch((e: unknown) => e)
    expect(caught).toBeInstanceOf(Error)
    expect(caught).toMatchObject(refusal)
  })
})
