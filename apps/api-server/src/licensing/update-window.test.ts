import { describe, expect, it } from 'vitest'
import {
  addYears,
  defaultUpdatesUntil,
  isCalendarDate,
  quoteLateRenewal,
  resolveUpdatesUntil,
  unsetUpdatesUntil,
} from './update-window'

describe('addYears', () => {
  it('keeps the day of the year', () => {
    expect(addYears('2026-10-21', 1)).toBe('2027-10-21')
    expect(addYears('2027-12-31', 2)).toBe('2029-12-31')
  })

  it('turns Feb 29 into Mar 1 in a common year, like SQLite, and keeps it in a leap year', () => {
    expect(addYears('2028-02-29', 1)).toBe('2029-03-01')
    expect(addYears('2028-02-29', 4)).toBe('2032-02-29')
  })
})

describe('isCalendarDate', () => {
  it('takes a real day as YYYY-MM-DD', () => {
    expect(isCalendarDate('2027-02-28')).toBe(true)
    expect(isCalendarDate('2028-02-29')).toBe(true)
  })

  it('refuses a day that does not exist, any other shape, and anything but a string', () => {
    for (const value of [
      '2027-02-30',
      '2027-02-29',
      '2027-13-01',
      '2027-00-10',
      '2027-2-3',
      '2027-02-03T00:00:00.000Z',
      ' 2027-02-03',
      '2027-02-03\n',
      '',
      'forever',
      'unset',
      20270203,
      null,
      undefined,
    ]) {
      expect(isCalendarDate(value), String(value)).toBe(false)
    }
  })
})

describe('defaultUpdatesUntil', () => {
  it('is a year after the UTC day of issue', () => {
    expect(defaultUpdatesUntil('2026-10-21T23:59:59.999Z')).toBe('2027-10-21')
    expect(defaultUpdatesUntil('2026-10-21T23:30:00-02:00')).toBe('2027-10-22')
    expect(defaultUpdatesUntil('2028-02-29T12:00:00.000Z')).toBe('2029-03-01')
  })

  it('is unknown without a readable issue date', () => {
    for (const issuedAt of [null, undefined, '', 'last March', '2026-02-30T00:00:00.000Z', '2026-02-03Tnoon']) {
      expect(defaultUpdatesUntil(issuedAt), String(issuedAt)).toBeUndefined()
    }
  })
})

describe('resolveUpdatesUntil', () => {
  const issuedAt = '2026-12-20T10:00:00.000Z'

  it('takes a stored date and a stored "forever" as they are', () => {
    expect(resolveUpdatesUntil('2030-01-31', issuedAt)).toBe('2030-01-31')
    expect(resolveUpdatesUntil(null, issuedAt)).toBeNull()
    expect(resolveUpdatesUntil(null, null)).toBeNull()
  })

  it('derives a year from the issue date for an unwritten, missing, or garbled window', () => {
    for (const stored of [unsetUpdatesUntil, undefined, 'soon', '', '2027-02-30', 0]) {
      expect(resolveUpdatesUntil(stored, issuedAt), String(stored)).toBe('2027-12-20')
    }
  })

  it('is unknown, never forever, when there is no issue date to derive from', () => {
    for (const stored of [unsetUpdatesUntil, undefined, 'soon']) {
      expect(resolveUpdatesUntil(stored, null), String(stored)).toBeUndefined()
      expect(resolveUpdatesUntil(stored, 'garbage'), String(stored)).toBeUndefined()
    }
  })
})

describe('quoteLateRenewal', () => {
  const updatesUntil = '2027-12-31'
  const quote = (today: string) => quoteLateRenewal({ updatesUntil, today })
  const oneYear = { years: 1, totalUsdCents: 3900, updatesUntil: '2028-12-31' }
  const twoYears = { years: 2, totalUsdCents: 7800, updatesUntil: '2029-12-31' }

  it("charges both years to someone who skipped 2028 and comes back at the start of 2029 (David's example)", () => {
    expect(quote('2029-01-01')).toEqual(twoYears)
  })

  it('counts a year from the old end when renewing early, on the last day, or the day after', () => {
    expect(quote('2027-06-01')).toEqual(oneYear)
    expect(quote('2027-12-31')).toEqual(oneYear)
    expect(quote('2028-01-01')).toEqual(oneYear)
  })

  it('starts the second year the day after the first one ends', () => {
    expect(quote('2028-12-31')).toEqual(oneYear)
    expect(quote('2029-12-31')).toEqual(twoYears)
  })

  it('never charges more than two years, and then covers a full year from today', () => {
    expect(quote('2030-01-01')).toEqual({ years: 2, totalUsdCents: 7800, updatesUntil: '2031-01-01' })
    expect(quote('2040-05-05')).toEqual({ years: 2, totalUsdCents: 7800, updatesUntil: '2041-05-05' })
  })

  it('handles a window that ended on Feb 29', () => {
    const leap = (today: string) => quoteLateRenewal({ updatesUntil: '2028-02-29', today })
    expect(leap('2029-03-01')).toEqual({ years: 1, totalUsdCents: 3900, updatesUntil: '2029-03-01' })
    expect(leap('2029-03-02')).toEqual({ years: 2, totalUsdCents: 7800, updatesUntil: '2030-03-01' })
  })

  it('refuses a date it cannot read rather than quoting a wrong price', () => {
    expect(() => quoteLateRenewal({ updatesUntil: '2027-02-30', today: '2028-01-01' })).toThrow(RangeError)
    expect(() => quoteLateRenewal({ updatesUntil, today: '2028-01-01T00:00:00.000Z' })).toThrow(RangeError)
  })
})
