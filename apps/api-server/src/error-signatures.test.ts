import { describe, expect, it } from 'vitest'
import { parseErrorSignatures, readSignaturesColumn } from './error-signatures'
import { handleRetentionSweep } from './scheduled'
import { applyMigrationsFrom, createSqliteD1 } from './sqlite-d1-test-helper'
import type { Bindings } from './types'

const KNOWN = 'e_0123456789'
const OTHER = 'e_abcdef0123'

describe('parseErrorSignatures', () => {
  it('reads what the app sends, in its order', () => {
    const sent = {
      entries: [
        { signature: OTHER, count: 3 },
        { signature: KNOWN, count: 1 },
      ],
      unsigned: 2,
    }
    expect(parseErrorSignatures(sent)).toEqual(sent)
  })

  it.each([undefined, null, 'e_0123456789', 7, [], {}, { entries: 'x' }, { unsigned: 3 }])(
    'reads %j as a client without signatures',
    (raw) => {
      expect(parseErrorSignatures(raw)).toBeNull()
    },
  )

  it.each([
    ['prose', { signature: '@someone look at #1', count: 1 }],
    ['a path', { signature: '/Users/test_user_1/a.txt', count: 1 }],
    ['a line after a good one', { signature: `${KNOWN}\n# Heading`, count: 1 }],
    ['uppercase', { signature: KNOWN.toUpperCase(), count: 1 }],
    ['one character too many', { signature: `${KNOWN}0`, count: 1 }],
    ['no count', { signature: KNOWN }],
    ['a zero count', { signature: KNOWN, count: 0 }],
    ['a negative count', { signature: KNOWN, count: -4 }],
    ['a fraction', { signature: KNOWN, count: 1.5 }],
    ['a string count', { signature: KNOWN, count: '3' }],
    ['null', null],
    ['a bare string', KNOWN],
  ])('takes an entry with %s as one error without a signature', (_name, entry) => {
    expect(parseErrorSignatures({ entries: [entry], unsigned: 0 })).toEqual({ entries: [], unsigned: 1 })
  })

  it('keeps 20 kinds, adds up repeats of one, and cuts a huge count', () => {
    const entries = Array.from({ length: 30 }, (_, i) => ({ signature: `e_${String(i).padStart(10, '0')}`, count: 1 }))
    expect(parseErrorSignatures({ entries, unsigned: 0 })).toMatchObject({
      entries: { length: 20 },
      unsigned: 1,
    })
    const twice = [
      { signature: KNOWN, count: 2 },
      { signature: KNOWN, count: 5 },
    ]
    expect(parseErrorSignatures({ entries: twice })).toEqual({ entries: [{ signature: KNOWN, count: 7 }], unsigned: 0 })
    expect(
      parseErrorSignatures({ entries: [{ signature: KNOWN, count: Number.MAX_SAFE_INTEGER }] })?.entries[0].count,
    ).toBe(100_000)
  })

  it('reads its own column back, and a broken one as none', () => {
    const signatures = { entries: [{ signature: KNOWN, count: 1 }], unsigned: 0 }
    expect(readSignaturesColumn(JSON.stringify(signatures))).toEqual(signatures)
    for (const stored of [undefined, null, '', '{', '"x"']) expect(readSignaturesColumn(stored)).toBeNull()
  })
})

describe('migration 0037 (error signatures)', () => {
  /** The insert of the Worker from before the migration, word for word. */
  const olderInsert = `INSERT INTO error_reports (short_id, kind, build_mode, app_version, os_version, arch, size_bytes, r2_key, user_note, email, os, log_watch)
         VALUES (?, 'auto', 'release', '0.52.0', 'macOS 27.0', 'aarch64', 1, 'k', NULL, NULL, 'macos', NULL)`

  it('keeps every row, and still takes an older Worker’s inserts', () => {
    const { sqlite } = createSqliteD1({ before: '0037' })
    sqlite.prepare(olderInsert).run('ERR-BEF22')
    applyMigrationsFrom(sqlite, '0037')
    sqlite.prepare(olderInsert).run('ERR-AFT22')
    expect(sqlite.prepare(`SELECT short_id, signatures FROM error_reports ORDER BY id`).all()).toEqual([
      { short_id: 'ERR-BEF22', signatures: null },
      { short_id: 'ERR-AFT22', signatures: null },
    ])
  })
})

describe('the retention sweep', () => {
  const daysAgo = (days: number) => new Date(Date.now() - days * 86_400_000).toISOString().slice(0, 10)

  it('drops an install’s allowance rows from before yesterday', async () => {
    const { d1, sqlite } = createSqliteD1()
    const insert = sqlite.prepare(
      `INSERT INTO error_report_allowance (install_key, short_id, day, signatures, stored) VALUES (?, 'ERR-AB234', ?, '[]', 1)`,
    )
    for (const days of [0, 1, 2, 9]) insert.run(`key-${String(days)}`, daysAgo(days))

    await handleRetentionSweep({ TELEMETRY_DB: d1 } as Bindings)

    expect(sqlite.prepare(`SELECT install_key FROM error_report_allowance ORDER BY install_key`).all()).toEqual([
      { install_key: 'key-0' },
      { install_key: 'key-1' },
    ])
  })

  it('drops only the long-quiet signatures that never got a card or a verdict', async () => {
    const { d1, sqlite } = createSqliteD1()
    const insert = sqlite.prepare(
      `INSERT INTO error_signatures (signature, status, first_seen, last_seen, reports, errors, issue_number) VALUES (?, ?, ?, ?, 1, 1, ?)`,
    )
    const quiet = `${daysAgo(95)} 10:00:00`
    insert.run('e_0000000001', 'new', quiet, quiet, null)
    insert.run('e_0000000002', 'new', quiet, quiet, 7)
    insert.run('e_0000000003', 'ignored', quiet, quiet, null)
    insert.run('e_0000000004', 'new', quiet, `${daysAgo(5)} 10:00:00`, null)

    await handleRetentionSweep({ TELEMETRY_DB: d1 } as Bindings)

    expect(sqlite.prepare(`SELECT signature FROM error_signatures ORDER BY signature`).all()).toEqual([
      { signature: 'e_0000000002' },
      { signature: 'e_0000000003' },
      { signature: 'e_0000000004' },
    ])
  })
})
