/**
 * Until when a license's updates run: the dates, and what a late renewal costs. Pure, no I/O.
 *
 * A window is the last UTC day covered, as `YYYY-MM-DD`, or `null` for "forever". The ledger keeps it
 * in `license_issuance.updates_until` (migration `0037`).
 */

/**
 * What the column holds when nobody wrote a window, so a reader derives the default. The column's
 * default, because an INSERT that doesn't name the column must never mean "forever".
 */
export const unsetUpdatesUntil = 'unset'

/** Whether this is a day that exists, as `YYYY-MM-DD`. */
export function isCalendarDate(value: unknown): value is string {
  if (typeof value !== 'string' || !/^\d{4}-\d{2}-\d{2}$/.test(value)) return false
  // JavaScript reads 2027-02-30 as Mar 2 or as nothing, depending on the shape. Both fail this.
  const parsed = new Date(`${value}T00:00:00.000Z`)
  return !Number.isNaN(parsed.getTime()) && parsed.toISOString().slice(0, 10) === value
}

/** `date` plus whole years. Feb 29 lands on Mar 1 in a common year, like SQLite's `date(x, '+1 year')`. */
export function addYears(date: string, years: number): string {
  const shifted = new Date(`${date}T00:00:00.000Z`)
  shifted.setUTCFullYear(shifted.getUTCFullYear() + years)
  return shifted.toISOString().slice(0, 10)
}

/** The UTC day of a timestamp, or undefined when it can't be read. */
export function utcDay(timestamp: string | null | undefined): string | undefined {
  // `Date.parse` guesses at free text, so the day has to be a real one first.
  if (!timestamp || !isCalendarDate(timestamp.slice(0, 10))) return undefined
  const parsed = Date.parse(timestamp)
  return Number.isNaN(parsed) ? undefined : new Date(parsed).toISOString().slice(0, 10)
}

/**
 * The updates a license comes with: a year, or its whole term when that's longer. Undefined when the
 * issue date can't be read. Only a hand-issued license has an `expiresAt` in our ledger.
 */
export function defaultUpdatesUntil(
  issuedAt: string | null | undefined,
  expiresAt?: string | null,
): string | undefined {
  const issuedOn = utcDay(issuedAt)
  if (issuedOn === undefined) return undefined
  const year = addYears(issuedOn, 1)
  const termEnd = utcDay(expiresAt)
  // ISO dates compare as text.
  return termEnd !== undefined && termEnd > year ? termEnd : year
}

/**
 * What a stored `updates_until` means: a day, `null` for forever, or undefined for "we don't know".
 *
 * `unset`, a missing column (undefined: the migration hasn't run), and garbage all read as the
 * default, counted from the row's own dates. ❌ Only a stored NULL may ever mean forever.
 */
export function resolveUpdatesUntil(
  stored: unknown,
  issuedAt: string | null,
  expiresAt: string | null,
): string | null | undefined {
  if (stored === null) return null
  return isCalendarDate(stored) ? stored : defaultUpdatesUntil(issuedAt, expiresAt)
}

const renewalYearUsdCents = 3900
const maxRenewalYears = 2

export interface RenewalQuote {
  /** Years of updates charged for. */
  years: number
  totalUsdCents: number
  /** The new window's last day, `YYYY-MM-DD`. */
  updatesUntil: string
}

/**
 * What renewing today costs, and until when it buys updates: $39 for each started year since the old
 * window ended. Renewing early or on the last day is one year from the old end, so nothing is lost.
 *
 * Decision: the rule is "at most two years of gap", which leaves open what happens past that. We
 * read it the way that's better for the customer: at most two started years are CHARGED ($78),
 * rather than two years of gap plus the year ahead ($117). Two years from the old end would already
 * be over by then, so the new window runs a year from today instead.
 */
export function quoteLateRenewal(params: { updatesUntil: string; today: string }): RenewalQuote {
  const { updatesUntil, today } = params
  if (!isCalendarDate(updatesUntil) || !isCalendarDate(today)) {
    throw new RangeError('A renewal quote needs both dates as YYYY-MM-DD')
  }
  for (let years = 1; years <= maxRenewalYears; years++) {
    const newEnd = addYears(updatesUntil, years)
    // ISO dates compare as text.
    if (newEnd >= today) return { years, totalUsdCents: years * renewalYearUsdCents, updatesUntil: newEnd }
  }
  return {
    years: maxRenewalYears,
    totalUsdCents: maxRenewalYears * renewalYearUsdCents,
    updatesUntil: addYears(today, 1),
  }
}
