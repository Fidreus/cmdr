/**
 * Issue a Cmdr license by hand: an evaluation for a prospect, a free seat for a partner company, a
 * thank-you for a testimonial or a bug report, or customer-service recovery.
 *
 * Run: node scripts/mint-license.js --email someone@example.com --note "why"
 *
 * The note is required and lands in the `license_issuance` ledger beside the key. That ledger is
 * what `/validate` answers from, so it's also what makes the license work at all.
 */

import { defaultApiUrl, describe, die, parseArgs, postAdmin, readAdminToken } from './admin-api.js'
import {
  describeUpdates,
  resolveExpiry,
  resolveIssuedAt,
  resolveUpdates,
  updatesMismatch,
  yearAfter,
} from './license-dates.js'

const usage = `Issue a Cmdr license by hand.

Usage:
  node scripts/mint-license.js --email <address> --note <why> [options]

Required:
  --email <address>   Who the license is for
  --note <why>        Why it's being issued, for example "Test Customer, Acme, evaluation"

Options:
  --name <name>       How the email greets them (default: "there")
  --org <name>        Organization the license is issued to, shown in the app
  --expires <when>    2027-01-31, or a span from the issue date: 30d, 6m, 1y. Omit for a perpetual license
  --issued-at <when>  Backdate the license: 2026-03-14 or an ISO timestamp, never in the future. For a
                      replacement, pass the ORIGINAL purchase date (Paddle's billed_at): it's signed into
                      the key, and purchase-anchored terms (like a year of updates) count from it
  --updates-until <when>
                      The last day of updates (2029-12-31), or forever. Omit for a year from the issue date
  --send              Email the key to --email. Without it, the key is only printed here
  --api <url>         API base URL (default: ${defaultApiUrl})
  --dry-run           Print what would be minted, and stop
  --help              This text

Examples:
  node scripts/mint-license.js --email test_user_13@example.com --org Acme \\
    --note "Test Customer, Acme, evaluation" --expires 90d --send

  node scripts/mint-license.js --email test_user_1@example.com --note "found the SMB reconnect bug"

  node scripts/mint-license.js --email test_user_2@example.com --org "Acme GmbH" \\
    --note "Replaces txn_01abc (wrong company name)" --issued-at 2026-03-14T09:30:00Z
`

const args = parseArgs(process.argv.slice(2), {
  booleans: ['send', 'dry-run', 'help'],
  known: ['email', 'note', 'name', 'org', 'expires', 'issued-at', 'updates-until', 'send', 'api', 'dry-run', 'help'],
})

if (args.help) {
  console.log(usage)
  process.exit(0)
}

if (!args.email) die(`Who is this license for? Pass --email.\n\n${usage}`)
if (!args.note || !args.note.trim()) {
  die(`Every hand-issued license needs a note saying who it's for and why. Pass --note.\n\n${usage}`)
}

const now = new Date()
const issuedAt = resolveIssuedAt(args['issued-at'], now)
if (issuedAt.error) die(issuedAt.error)
const issueDate = new Date(issuedAt.value ?? now)
const expiresAt = resolveExpiry(args.expires, { issuedAt: issueDate, now })
if (expiresAt.error) die(expiresAt.error)
const updatesUntil = resolveUpdates(args['updates-until'], { issuedAt: issueDate })
if (updatesUntil.error) die(updatesUntil.error)

const request = {
  email: args.email,
  note: args.note.trim(),
  customerName: args.name,
  organizationName: args.org,
  expiresAt: expiresAt.value,
  issuedAt: issuedAt.value,
  // Undefined (no flag) drops out of the JSON, and null means forever.
  updatesUntil: updatesUntil.value,
  sendEmail: args.send === true,
}

const apiUrl = args.api ?? defaultApiUrl

// Only the email for a perpetual license names a window (`getLicenseDescription`, `src/email/license.ts`).
const isOtherWindow = updatesUntil.value !== undefined && updatesUntil.value !== yearAfter(issueDate)
if (args.send && isOtherWindow && !expiresAt.value) {
  console.log(
    `Note: the license email says "one year of updates", but this license gets them ${describeUpdates(updatesUntil.value)}. ` +
      `Tell ${args.email} yourself.\n`,
  )
}

if (args['dry-run']) {
  console.log(`Would mint against ${apiUrl}:`)
  console.log(JSON.stringify(request, null, 2))
  process.exit(0)
}

const minted = await postAdmin('/admin/generate', request, { apiUrl, token: readAdminToken() })

console.log(`\nLicense issued for ${args.email}:\n`)
console.log(describe(minted))
console.log(`  Note:        ${request.note}`)
const warning = updatesMismatch(updatesUntil.value, minted.updatesUntil)
if (warning) console.error(`\n${warning}`)
console.log(
  minted.emailed
    ? `\nThe key is on its way to ${args.email}.`
    : `\nNothing was emailed. Send ${minted.code} over yourself, or re-run with --send.`,
)
console.log(`\nTo take it back later: node scripts/revoke-license.js --code ${minted.code}\n`)
