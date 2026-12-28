import { describe, expect, it } from 'vitest'
import { describeHandIssued, reviewWindow } from './hand-issued-windows.js'

const early = '2026-12-14T23:59:59.999Z'
const late = '2026-12-15T00:00:00.000Z'

function license(overrides = {}) {
  return {
    transactionId: 'manual-TESTTESTTEST',
    source: 'manual',
    state: 'active',
    customerEmail: 'test_user_1@example.com',
    organizationName: 'Test Corp',
    shortCodes: ['CMDR-2345-6789-ABCD'],
    note: 'grandfathered for test_user_1',
    claimedAt: late,
    issuedAt: '2026-11-02T09:30:00.000Z',
    expiresAt: null,
    updatesUntil: null,
    ...overrides,
  }
}

describe('reviewWindow', () => {
  it('is fine with an early license that gets updates forever, and flags one that does not', () => {
    expect(reviewWindow(license({ claimedAt: early }))).toMatch(/^ok/)
    expect(reviewWindow(license({ claimedAt: early, updatesUntil: '2027-12-14' }))).toMatch(/^CHECK/)
  })

  it('flags every later license that is forever because of a word in its note', () => {
    for (const note of ['grandfathered', 'Not Grandfathered', 'updates Forever'])
      expect(reviewWindow(license({ note }))).toMatch(/^CHECK/)
  })

  it('flags every later license with an end, since a promise may be worded some other way', () => {
    expect(reviewWindow(license({ note: 'reissue, keeps updates', updatesUntil: '2027-12-15' }))).toMatch(/^CHECK/)
    expect(reviewWindow(license({ updatesUntil: '2027-12-15' }))).toMatch(/^CHECK: its note/)
  })

  it('leaves a later license alone that was minted or set to forever', () => {
    expect(reviewWindow(license({ note: null }))).not.toMatch(/CHECK/)
  })
})

describe('describeHandIssued', () => {
  it('prints an id, dates, and the window, and nothing personal', () => {
    const [block] = describeHandIssued([license()])

    expect(block).toContain('manual-TESTTESTTEST')
    expect(block).toContain('2026-12-15')
    expect(block).toContain('Updates:    forever')
    for (const personal of ['test_user_1', 'example.com', 'Test Corp', 'CMDR-']) expect(block).not.toContain(personal)
  })

  it('leaves out purchases and revoked licenses, and starts with the oldest', () => {
    const blocks = describeHandIssued([
      license({ transactionId: 'manual-LATE' }),
      license({ transactionId: 'manual-EARLY', claimedAt: early }),
      license({ transactionId: 'manual-REVOKED', state: 'revoked' }),
      license({ transactionId: 'txn_1', source: 'paddle' }),
    ])
    expect(blocks.map((block) => block.split('\n')[0])).toEqual(['manual-EARLY', 'manual-LATE'])
  })

  it("prints a license from a server that doesn't send windows yet", () => {
    expect(describeHandIssued([license({ updatesUntil: undefined })])[0]).toContain("didn't say")
  })
})
