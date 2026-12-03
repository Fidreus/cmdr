/**
 * Reads style dumps (`test/e2e-playwright/style-dump.spec.ts`) and prints Markdown.
 *
 *   node scripts/style-dump-compare.ts <old.jsonl> <new.jsonl>   diff, grouped by component file
 *   node scripts/style-dump-compare.ts --defaults <dump.jsonl>   non-title text at the browser's 16px
 *
 * Exits 1 when the diff finds a change or the defaults report finds a hit, so a script
 * can gate on it. `test/e2e-playwright/DETAILS.md` § "The style dump".
 */

import { readFileSync } from 'node:fs'
import { defaultSizeHits, diffDumps, formatDefaultSizeReport, formatDiff, parseDump } from './style-dump-lib.ts'

const usage =
  'usage: node scripts/style-dump-compare.ts <old.jsonl> <new.jsonl>\n' +
  '       node scripts/style-dump-compare.ts --defaults <dump.jsonl>'

function main(args: string[]): number {
  if (args[0] === '--defaults' && args.length === 2) {
    const rows = parseDump(readFileSync(args[1], 'utf8'))
    const hits = defaultSizeHits(rows)
    console.log(formatDefaultSizeReport(hits, rows))
    return hits.length > 0 ? 1 : 0
  }
  if (args.length === 2 && !args[0].startsWith('--')) {
    const diff = diffDumps(parseDump(readFileSync(args[0], 'utf8')), parseDump(readFileSync(args[1], 'utf8')))
    console.log(formatDiff(diff))
    return diff.changed.size > 0 || diff.onlyInOld.length > 0 || diff.onlyInNew.length > 0 ? 1 : 0
  }
  console.error(usage)
  return 2
}

process.exit(main(process.argv.slice(2)))
