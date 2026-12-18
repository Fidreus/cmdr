import { describe, expect, it } from 'vitest'
import { resolveExpiry, resolveIssuedAt } from './license-dates.js'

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
