/**
 * Confirm or correct which hand-issued licenses get updates forever, one at a time.
 *
 * Run: node scripts/license-windows.js
 *
 * Migration 0037 decides by date and by the words "grandfather" and "forever" in the note, leaning towards
 * the customer, so a note like "not grandfathered" gets forever too. This lists what it decided, and sets
 * one license at a time.
 */

import { callAdmin, defaultApiUrl, die, parseArgs, readAdminToken } from './admin-api.js'
import { describeHandIssued } from './hand-issued-windows.js'
import { describeUpdates, resolveUpdates } from './license-dates.js'

const usage = `List the hand-issued Cmdr licenses with their update windows, or set one.

Usage:
  node scripts/license-windows.js
  node scripts/license-windows.js --id <manual-XXXXXXXXXXXX> --updates-until <forever | 2027-12-31>

The list only reads. It shows ids and dates, never a name, an email, a note, or a code. To see who a
license is for, look the id up on the dashboard's Licenses page.

Options:
  --id <id>                The license to set
  --updates-until <when>   Its last day of updates, or forever
  --api <url>              API base URL (default: ${defaultApiUrl})
  --help                   This text
`

const args = parseArgs(process.argv.slice(2), { booleans: ['help'], known: ['id', 'updates-until', 'api', 'help'] })

if (args.help) {
  console.log(usage)
  process.exit(0)
}
if (Boolean(args.id) !== Boolean(args['updates-until'])) die(`Pass --id and --updates-until together.\n\n${usage}`)

const options = { apiUrl: args.api ?? defaultApiUrl, token: undefined }

if (args.id) {
  // The server knows the issue date and refuses a day that's too early, so any day goes from here.
  const updates = resolveUpdates(args['updates-until'], { issuedAt: new Date(0) })
  if (updates.error) die(updates.error)
  options.token = readAdminToken()
  const path = `/admin/licenses/${encodeURIComponent(args.id)}/updates-until`
  const result = await callAdmin('PUT', path, { updatesUntil: updates.value }, options)
  console.log(`\n${result.transactionId}`)
  console.log(`  Was: ${describeUpdates(result.previous)}`)
  console.log(`  Now: ${describeUpdates(result.updatesUntil)}\n`)
} else {
  options.token = readAdminToken()
  const { licenses } = await callAdmin('GET', '/admin/licenses', undefined, options)
  const blocks = describeHandIssued(licenses)
  console.log(`\n${blocks.join('\n\n') || 'No hand-issued licenses.'}\n`)
  console.log(`Set one with:\n  node scripts/license-windows.js --id <id> --updates-until <forever | 2027-12-31>\n`)
}
