/**
 * Rehearse migration 0037 (license update windows) on a copy of the ledger, before it lands.
 *
 * Run: node scripts/rehearse-update-windows.js --print-query
 *
 * It never connects to anything. You read the copy yourself with a SELECT that leaves out everything
 * personal, and pipe it in. The migration then runs on an in-memory database.
 */

import { text } from 'node:stream/consumers'
import { die, parseArgs } from './admin-api.js'
import { copyQuery, parseCopy, rehearse } from './update-window-rehearsal.js'

const usage = `Rehearse migration 0037 on a copy of the license ledger, in memory.

Usage, from apps/api-server (\`--remote\` only reads production here, \`--local\` tries it on the dev database):
  pnpm exec wrangler d1 execute TELEMETRY_DB --remote --json \\
    --command "$(node scripts/rehearse-update-windows.js --print-query)" \\
    | node scripts/rehearse-update-windows.js

It prints the licenses per kind, before and after, and exits with 1 if the migration would give any
license another window than it should. ❌ The counts are business data: don't paste them into the public repo.

Options:
  --print-query   Print the SELECT that makes the copy. It reads no name, email, note, code, or id
  --help          This text
`

const args = parseArgs(process.argv.slice(2), { booleans: ['print-query', 'help'], known: ['print-query', 'help'] })

if (args.help || (!args['print-query'] && process.stdin.isTTY)) {
  console.log(usage)
  process.exit(0)
}
if (args['print-query']) {
  console.log(copyQuery)
  process.exit(0)
}

let rows
try {
  // ❌ Not `readFileSync(0)`: it throws EAGAIN on a pipe whose other end hasn't written yet.
  rows = parseCopy(await text(process.stdin))
} catch (error) {
  die(`Can't read the copy: ${error.message}\n\n${usage}`)
}

const { kinds, problems } = rehearse(rows)
const table = Object.fromEntries(
  [...kinds].sort().map(([kind, counts]) => [
    kind,
    {
      Before: counts.before,
      After: counts.after,
      Forever: counts.forever,
      'A year': counts.year,
      'Longer term': counts.longer,
      'Not set': counts.notSet,
    },
  ]),
)
console.table(table)

if (problems.length > 0) die(`❌ Don't land this:\n${problems.map((problem) => `  ${problem}`).join('\n')}`)
console.log('Every license got the window it should, and nothing else changed.')
if (kinds.has('Hand-issued later, forever by its note')) {
  console.log('Some get updates forever only because of what their note says. After landing, check them with')
  console.log('  node scripts/license-windows.js')
}
