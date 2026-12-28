/**
 * Migration `0037` on a copy of the ledger in memory: what it would do, counted per kind of license.
 * The pure half of `rehearse-update-windows.js`.
 */

import { readdirSync, readFileSync } from 'node:fs'
import { DatabaseSync } from 'node:sqlite'
import { defaultUpdatesUntil, unsetUpdatesUntil } from '../src/licensing/update-window.ts'

const migrationsDir = new URL('../migrations/', import.meta.url)
const rehearsed = '0037'

/**
 * Reads what the migration looks at and nothing else. ❌ Never add a name, an email, a note, a code,
 * or a transaction id. The note comes back as the one yes or no the migration asks of it.
 */
export const copyQuery = `SELECT source, claimed_at, issued_at, expires_at, COALESCE(note LIKE '%grandfather%' OR note LIKE '%forever%', 0) AS note_match FROM license_issuance`

const copiedColumns = ['source', 'claimed_at', 'issued_at', 'expires_at', 'note_match']

/** The rows in what `wrangler d1 execute --json` printed, or a thrown error that says what's wrong. */
export function parseCopy(json) {
  const rows = JSON.parse(json)?.[0]?.results
  if (!Array.isArray(rows)) throw new Error("That isn't the output of `wrangler d1 execute --json`.")
  if (rows.length === 0) throw new Error('The copy is empty, so a rehearsal on it would prove nothing.')
  const missing = copiedColumns.filter((column) => !(column in rows[0]))
  if (missing.length > 0) throw new Error(`The copy lacks ${missing.join(', ')}. Use the query from --print-query.`)
  return rows
}

function kindOf(row) {
  if (row.source === 'paddle') return row.issued_at ? 'Purchase' : 'Purchase, never issued'
  if (row.claimed_at < '2026-12-15') return 'Hand-issued before 2026-12-15'
  return row.note_match ? 'Hand-issued later, forever by its note' : 'Hand-issued later'
}

/** What the migration should store for a row, worked out without its SQL. Null: forever. */
function expectedWindow(row) {
  const isExempt = row.source === 'manual' && (row.claimed_at < '2026-12-15' || row.note_match)
  return isExempt ? null : (defaultUpdatesUntil(row.issued_at, row.expires_at) ?? unsetUpdatesUntil)
}

function windowName(row, window) {
  if (window === null) return 'forever'
  if (window === unsetUpdatesUntil) return 'notSet'
  return window === defaultUpdatesUntil(row.issued_at) ? 'year' : 'longer'
}

function migrationsWhere(isIncluded) {
  return readdirSync(migrationsDir)
    .filter((file) => file.endsWith('.sql') && isIncluded(file.slice(0, 4)))
    .sort()
    .map((file) => readFileSync(new URL(file, migrationsDir), 'utf8'))
    .join('\n')
}

/**
 * Load the rows into the schema from before the migration, run it, and compare. `migrationSql` is a
 * seam for the tests, which check that a broken migration is noticed.
 *
 * `kinds` counts the rows per kind before and after, and the windows after. `problems` is empty when
 * the migration did exactly what it should.
 */
export function rehearse(rows, migrationSql = migrationsWhere((number) => number === rehearsed)) {
  const db = new DatabaseSync(':memory:')
  db.exec(migrationsWhere((number) => number < rehearsed))
  const insert = db.prepare(
    `INSERT INTO license_issuance (transaction_id, source, claimed_at, issued_at, expires_at, note)
     VALUES (?, ?, ?, ?, ?, ?)`,
  )
  rows.forEach((row, i) => {
    const note = row.note_match ? 'grandfathered' : null
    insert.run(`row-${i}`, row.source, row.claimed_at, row.issued_at, row.expires_at, note)
  })
  const read = () =>
    new Map(
      db
        .prepare('SELECT * FROM license_issuance')
        .all()
        .map((row) => [row.transaction_id, row]),
    )
  const before = read()
  db.exec(migrationSql)
  const after = read()
  db.close()

  const kinds = new Map()
  const problems = []
  rows.forEach((row, i) => {
    const kind = kindOf(row)
    const counts = kinds.get(kind) ?? { before: 0, after: 0, forever: 0, year: 0, longer: 0, notSet: 0 }
    kinds.set(kind, counts)
    counts.before++
    const migrated = after.get(`row-${i}`)
    if (!migrated) {
      problems.push(`${kind}: a row is gone`)
      return
    }
    counts.after++
    const { updates_until: window, ...rest } = migrated
    counts[windowName(row, window)]++
    const expected = expectedWindow(row)
    if (window !== expected) problems.push(`${kind}: got ${window ?? 'forever'}, expected ${expected ?? 'forever'}`)
    if (JSON.stringify(rest) !== JSON.stringify(before.get(`row-${i}`)))
      problems.push(`${kind}: another column changed`)
  })
  if (after.size > rows.length) problems.push('There are more rows than before')
  return { kinds, problems }
}
