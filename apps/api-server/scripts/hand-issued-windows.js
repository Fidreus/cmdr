/**
 * Which hand-issued licenses get updates forever, laid out so David can confirm each one. The pure half
 * of `license-windows.js`.
 */

import { describeUpdates } from './license-dates.js'

/** What migration `0037` looks for in a note. It's a guess: "not grandfathered" matches too. */
const suggestsForever = /grandfather|forever/i

/** Hand-issued licenses from before this UTC day get updates forever (`docs/business/licensing.md`). */
const exemptBefore = '2026-12-15'

/**
 * What to look at on one license, or that nothing is. Migration `0037` decided the exemptions by a date
 * and by words in a free-text note, so every answer that rests on the note is one to check.
 */
export function reviewWindow({ claimedAt, note, updatesUntil }) {
  const isForever = updatesUntil === null
  if (claimedAt < exemptBefore) {
    return isForever ? 'ok: handed out before 2026-12-15' : 'CHECK: from before 2026-12-15, so it should be forever'
  }
  if (suggestsForever.test(note ?? '')) {
    return isForever
      ? 'CHECK: forever, and only its note says why ("grandfather" or "forever")'
      : 'CHECK: its note has "grandfather" or "forever" in it, but its updates end'
  }
  return isForever ? 'forever, as it was minted or set' : 'CHECK if you promised it updates forever'
}

/**
 * One block per hand-issued license that isn't revoked, oldest first. ❌ Never print the email, the
 * organization, the note, or a code: this output gets pasted around.
 */
export function describeHandIssued(licenses) {
  return licenses
    .filter((license) => license.source === 'manual' && license.state !== 'revoked')
    .sort((a, b) => a.claimedAt.localeCompare(b.claimedAt))
    .map((license) =>
      [
        license.transactionId,
        `  Handed out: ${license.claimedAt.slice(0, 10)}`,
        `  Issued:     ${license.issuedAt?.slice(0, 10) ?? 'unknown'}`,
        `  Expires:    ${license.expiresAt?.slice(0, 10) ?? 'never'}`,
        `  Updates:    ${describeUpdates(license.updatesUntil)}`,
        `  ${reviewWindow(license)}`,
      ].join('\n'),
    )
}
