/**
 * Deletes the declarations a style-dump redundancy report proved redundant
 * (`test/e2e-playwright/style-dump.spec.ts` with `CMDR_STYLE_DUMP_REDUNDANCY`).
 *
 *   node scripts/style-dump-codemod.ts <redundancy.json> [--dry-run]
 *
 * CSS-aware: each file is re-parsed with Svelte's CSS parser, and a declaration is
 * deleted only where its recorded offset, property, and value all still match, so a
 * file edited since the sweep is refused rather than cut at a stale offset. A rule
 * the deletions empty goes whole. Run from `apps/desktop`.
 * `test/e2e-playwright/DETAILS.md` § "The style dump".
 */

import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { parse } from 'svelte/compiler'
import { deleteDeclarations, type DeletionTarget } from './style-dump-lib.ts'

interface Report {
  redundant: (DeletionTarget & { file: string })[]
}

function main(args: string[]): number {
  const dryRun = args.includes('--dry-run')
  const paths = args.filter((a) => a !== '--dry-run')
  if (paths.length !== 1) {
    console.error('usage: node scripts/style-dump-codemod.ts <redundancy.json> [--dry-run]')
    return 2
  }
  const report = JSON.parse(readFileSync(paths[0], 'utf8')) as Report
  const byFile = new Map<string, DeletionTarget[]>()
  for (const target of report.redundant) byFile.set(target.file, [...(byFile.get(target.file) ?? []), target])

  let removed = 0
  let refused = 0
  for (const [file, targets] of [...byFile.entries()].sort((a, b) => (a[0] < b[0] ? -1 : 1))) {
    const path = join(process.cwd(), file)
    const source = readFileSync(path, 'utf8')
    const result = deleteDeclarations(file, source, targets)
    // The output must still parse, or nothing is written for this file.
    try {
      parse(file.endsWith('.css') ? `<style>${result.output}</style>` : result.output, { modern: true })
    } catch (err) {
      console.error(
        `${file}: the edit no longer parses, left untouched (${err instanceof Error ? err.message : String(err)})`,
      )
      refused += targets.length
      continue
    }
    for (const miss of result.missing) {
      console.error(
        `${file}:${String(miss.line)} \`${miss.selector} { ${miss.property}: ${miss.value} }\` is no longer at its recorded offset; skipped`,
      )
    }
    for (const line of result.emptiedRules) console.log(`emptied, removed whole: ${line}`)
    for (const line of result.commentWarnings) console.log(`review: ${line}`)
    removed += result.removed
    refused += result.missing.length
    if (!dryRun && result.removed > 0) writeFileSync(path, result.output)
  }
  console.log(
    `${dryRun ? 'would remove' : 'removed'} ${String(removed)} declarations in ${String(byFile.size)} files; ${String(refused)} refused`,
  )
  return refused > 0 ? 1 : 0
}

process.exit(main(process.argv.slice(2)))
