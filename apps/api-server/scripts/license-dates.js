/**
 * The dates `mint-license.js` sends, kept pure so they're tested (`license-dates.test.js`).
 *
 * Decision: an `--expires` span counts from the ISSUE date. Without `--issued-at` that's now, as
 * it always was; with it, a replacement keeps the original term (bought 2026-03-14 for a year →
 * ends 2027-03-14). A term that already ran out is refused rather than minted born expired. A bare
 * `--expires` date is an end date and ignores the issue date.
 *
 * Each returns `{ value }` (undefined when the flag is absent) or `{ error }` for the script to print.
 */

const bareDate = /^\d{4}-\d{2}-\d{2}$/

/** `2026-03-14` (the start of that day, UTC) or an exact ISO timestamp, never in the future. */
export function resolveIssuedAt(value, now) {
  if (!value) return { value: undefined }
  const trimmed = value.trim()
  const parsed = Date.parse(bareDate.test(trimmed) ? `${trimmed}T00:00:00.000Z` : trimmed)
  if (Number.isNaN(parsed)) {
    return { error: `Can't read "${value}" as a date. Use 2026-03-14, or an ISO timestamp like Paddle's billed_at.` }
  }
  if (parsed > now.getTime())
    return { error: `--issued-at ${value} is in the future. A license is issued now or earlier.` }
  return { value: new Date(parsed).toISOString() }
}

/** `2027-01-31` (through the end of that day), or a span from the issue date: `30d`, `6m`, `1y`. */
export function resolveExpiry(value, { issuedAt, now }) {
  if (!value) return { value: undefined }
  const trimmed = value.trim()

  let expiry
  const span = /^(\d+)([dmy])$/i.exec(trimmed)
  if (span) {
    const amount = Number(span[1])
    expiry = new Date(issuedAt.getTime())
    if (span[2].toLowerCase() === 'd') expiry.setUTCDate(expiry.getUTCDate() + amount)
    if (span[2].toLowerCase() === 'm') expiry.setUTCMonth(expiry.getUTCMonth() + amount)
    if (span[2].toLowerCase() === 'y') expiry.setUTCFullYear(expiry.getUTCFullYear() + amount)
  } else {
    // A bare date means the whole of that day, which is what "valid until the 31st" means to a
    // person. `Date.parse` would otherwise put the expiry at midnight, a day early.
    const parsed = Date.parse(bareDate.test(trimmed) ? `${trimmed}T23:59:59.999Z` : trimmed)
    if (Number.isNaN(parsed)) {
      return { error: `Can't read "${value}" as a date. Use 2027-01-31, or a span like 30d / 6m / 1y.` }
    }
    expiry = new Date(parsed)
  }

  if (expiry.getTime() <= now.getTime()) {
    return {
      error: `--expires ${value} ends ${expiry.toISOString().slice(0, 10)}, which has passed (a span counts from the issue date). The license would be born expired.`,
    }
  }
  return { value: expiry.toISOString() }
}
