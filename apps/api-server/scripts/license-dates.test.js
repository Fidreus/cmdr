import { describe, expect, it } from 'vitest'
import {
  describeUpdates,
  resolveExpiry,
  resolveIssuedAt,
  resolveUpdates,
  updatesMismatch,
  yearAfter,
} from './license-dates.js'

const now = new Date('2026-12-18T12:00:00.000Z')

describe('resolveIssuedAt', () => {
  it('is absent when the flag is', () => {
    expect(resolveIssuedAt(undefined, now)).toEqual({ value: undefined })
  })

  it('reads a bare date as the start of that day, UTC', () => {
    expect(resolveIssuedAt('2026-03-14', now)).toEqual({ value: '2026-03-14T00:00:00.000Z' })
  })

  it('keeps an exact timestamp, like a Paddle billed_at', () => {
    expect(resolveIssuedAt('2026-03-14T09:30:12.345Z', now)).toEqual({ value: '2026-03-14T09:30:12.345Z' })
  })

  it('refuses a future date and an unreadable one', () => {
    expect(resolveIssuedAt('2026-12-19', now)).toHaveProperty('error')
    expect(resolveIssuedAt('last March', now)).toHaveProperty('error')
  })
})

describe('resolveExpiry', () => {
  it('is absent (perpetual) when the flag is', () => {
    expect(resolveExpiry(undefined, { issuedAt: now, now })).toEqual({ value: undefined })
  })

  it('counts a span from now when the license is issued now', () => {
    expect(resolveExpiry('30d', { issuedAt: now, now })).toEqual({ value: '2027-01-17T12:00:00.000Z' })
  })

  it('counts a span from a backdated issue date, so a replacement keeps the original term', () => {
    const issuedAt = new Date('2026-03-14T09:30:00.000Z')
    expect(resolveExpiry('1y', { issuedAt, now })).toEqual({ value: '2027-03-14T09:30:00.000Z' })
  })

  it('refuses a term that already ran out, rather than minting a license born expired', () => {
    const issuedAt = new Date('2026-03-14T00:00:00.000Z')
    expect(resolveExpiry('6m', { issuedAt, now })).toHaveProperty('error')
  })

  it('reads a bare date as the end of that day, whatever the issue date', () => {
    const issuedAt = new Date('2026-03-14T00:00:00.000Z')
    expect(resolveExpiry('2027-01-31', { issuedAt, now })).toEqual({ value: '2027-01-31T23:59:59.999Z' })
  })

  it('refuses something it cannot read', () => {
    expect(resolveExpiry('soon', { issuedAt: now, now })).toHaveProperty('error')
  })
})

describe('yearAfter', () => {
  it('is the same UTC day a year on, and Mar 1 for Feb 29, like the server counts', () => {
    expect(yearAfter(new Date('2026-12-18T23:59:59.999Z'))).toBe('2027-12-18')
    expect(yearAfter(new Date('2028-02-29T12:00:00.000Z'))).toBe('2029-03-01')
  })
})

describe('resolveUpdates', () => {
  const issuedAt = new Date('2026-03-14T09:30:00.000Z')

  it('is absent when the flag is, so the server gives the year', () => {
    expect(resolveUpdates(undefined, { issuedAt })).toEqual({ value: undefined })
  })

  it('reads "forever" as null, in any case', () => {
    expect(resolveUpdates('forever', { issuedAt })).toEqual({ value: null })
    expect(resolveUpdates(' Forever ', { issuedAt })).toEqual({ value: null })
  })

  it('takes a day, down to the issue day itself', () => {
    expect(resolveUpdates('2029-12-31', { issuedAt })).toEqual({ value: '2029-12-31' })
    expect(resolveUpdates('2026-03-14', { issuedAt })).toEqual({ value: '2026-03-14' })
  })

  it('refuses a day before the issue date, one that does not exist, and anything else', () => {
    for (const value of ['2026-03-13', '2027-02-30', '2029-12-31T00:00:00Z', '2y', 'never', '']) {
      expect(resolveUpdates(value, { issuedAt }), value).toHaveProperty('error')
    }
  })
})

describe('describeUpdates', () => {
  it('prints a day, forever, and an answer that says nothing', () => {
    expect(describeUpdates('2027-12-18')).toBe('until 2027-12-18')
    expect(describeUpdates(null)).toBe('forever')
    expect(describeUpdates(undefined)).toContain("didn't say")
  })
})

describe('updatesMismatch', () => {
  it('is quiet when the server confirms the window, or when none was asked for', () => {
    expect(updatesMismatch(null, null)).toBeUndefined()
    expect(updatesMismatch('2029-12-31', '2029-12-31')).toBeUndefined()
    expect(updatesMismatch(undefined, undefined)).toBeUndefined()
    expect(updatesMismatch(undefined, '2027-12-18')).toBeUndefined()
  })

  it('warns when an older server drops the window, or answers another one', () => {
    expect(updatesMismatch(null, undefined)).toContain('forever')
    expect(updatesMismatch('2029-12-31', undefined)).toContain('2029-12-31')
    expect(updatesMismatch(null, '2027-12-18')).toContain('2027-12-18')
  })
})
