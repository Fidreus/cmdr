import { describe, expect, it } from 'vitest'
import { applyMigrationsFrom, createSqliteD1 } from '../sqlite-d1-test-helper'
import { defaultUpdatesUntil } from './update-window'

interface SeedRow {
  id: string
  source?: 'paddle' | 'manual'
  claimedAt?: string
  issuedAt?: string | null
  expiresAt?: string | null
  revokedAt?: string | null
  note?: string | null
}

/** Migration 0037 against the schema it meets in production, on a real SQLite. */
function migrated(rows: SeedRow[]) {
  const { sqlite } = createSqliteD1({ before: '0037' })
  const insert = sqlite.prepare(
    `INSERT INTO license_issuance (transaction_id, source, claimed_at, issued_at, expires_at, revoked_at, note)
     VALUES (?, ?, ?, ?, ?, ?, ?)`,
  )
  for (const row of rows) {
    const issuedAt = row.issuedAt === undefined ? '2026-12-20T10:00:00.000Z' : row.issuedAt
    insert.run(
      row.id,
      row.source ?? 'paddle',
      row.claimedAt ?? '2026-12-20T10:00:00.000Z',
      issuedAt,
      row.expiresAt ?? null,
      row.revokedAt ?? null,
      row.note ?? null,
    )
  }
  applyMigrationsFrom(sqlite, '0037')
  return sqlite
}

function windowAfter(row: Omit<SeedRow, 'id'>): unknown {
  return migrated([{ id: 'one', ...row }])
    .prepare('SELECT updates_until FROM license_issuance')
    .get()?.updates_until
}

describe('migration 0037 (license update windows)', () => {
  it('exempts a hand-issued license from before 2026-12-15', () => {
    const issued = '2026-12-14T23:59:59.999Z'
    expect(windowAfter({ source: 'manual', claimedAt: issued, issuedAt: issued, note: 'a friend' })).toBeNull()
  })

  it('errs towards the customer on a later one: any note that suggests forever counts', () => {
    for (const note of ['grandfather clause', 'Reissue, keeps updates Forever', 'not grandfathered']) {
      expect(windowAfter({ source: 'manual', note }), note).toBeNull()
    }
  })

  it('exempts one handed out later whose note says grandfathered, in any case', () => {
    expect(windowAfter({ source: 'manual', note: 'Reissue, grandfathered: updates forever' })).toBeNull()
    expect(windowAfter({ source: 'manual', note: 'Grandfathered reissue' })).toBeNull()
  })

  it('exempts by the rule alone, even with no issue date', () => {
    expect(windowAfter({ source: 'manual', claimedAt: '2026-10-01T00:00:00.000Z', issuedAt: null })).toBeNull()
  })

  it('gives a hand-issued license from 2026-12-15 on a year, with a note or without', () => {
    const issued = '2026-12-15T00:00:00.000Z'
    expect(windowAfter({ source: 'manual', claimedAt: issued, issuedAt: issued, note: 'evaluation' })).toBe(
      '2027-12-15',
    )
    expect(windowAfter({ source: 'manual', claimedAt: issued, issuedAt: issued, note: null })).toBe('2027-12-15')
  })

  it('counts a backdated hand-issued license from its issue date, and does not exempt it for that date', () => {
    expect(
      windowAfter({ source: 'manual', claimedAt: '2026-12-18T10:00:00.000Z', issuedAt: '2026-11-02T09:30:00.000Z' }),
    ).toBe('2027-11-02')
  })

  it('gives a purchase a year, however early it was and whatever its note says', () => {
    const issued = '2026-10-21T08:00:00.000Z'
    expect(windowAfter({ claimedAt: issued, issuedAt: issued })).toBe('2027-10-21')
    expect(windowAfter({ claimedAt: issued, issuedAt: issued, note: 'not grandfathered' })).toBe('2027-10-21')
  })

  it('ends a Feb 29 purchase on Mar 1', () => {
    expect(windowAfter({ issuedAt: '2028-02-29T12:00:00.000Z' })).toBe('2029-03-01')
  })

  it('keeps a longer term that is already recorded, and ignores a shorter one', () => {
    const base = { source: 'manual' as const, issuedAt: '2026-12-20T10:00:00.000Z' }
    expect(windowAfter({ ...base, expiresAt: '2028-12-31T23:59:59.999Z' })).toBe('2028-12-31')
    expect(windowAfter({ ...base, expiresAt: '2027-01-31T23:59:59.999Z' })).toBe('2027-12-20')
    expect(windowAfter({ ...base, expiresAt: 'whenever' })).toBe('2027-12-20')
  })

  it('leaves a row that was never issued unset: claimed, or born revoked', () => {
    expect(windowAfter({ issuedAt: null })).toBe('unset')
    expect(windowAfter({ issuedAt: null, revokedAt: '2026-12-20T10:00:00.000Z' })).toBe('unset')
  })

  it('leaves an unreadable issue date unset, never forever', () => {
    expect(windowAfter({ issuedAt: 'last March' })).toBe('unset')
    expect(windowAfter({ issuedAt: '' })).toBe('unset')
    expect(windowAfter({ issuedAt: 'last March', expiresAt: '2029-01-01T00:00:00.000Z' })).toBe('unset')
  })

  it("marks what the previous Worker writes after the migration as unset: a purchase's claim and a hand-issued row", () => {
    const sqlite = migrated([])
    // The statements of the Worker that still serves between the migration and the deploy.
    sqlite
      .prepare(
        `INSERT INTO license_issuance (transaction_id, event_id, claimed_at) VALUES (?, ?, ?)
         ON CONFLICT(transaction_id) DO NOTHING RETURNING transaction_id`,
      )
      .get('txn_gap', 'evt_gap', '2026-12-28T10:00:00.000Z')
    sqlite
      .prepare(
        `UPDATE license_issuance
         SET short_codes = ?, quantity = ?, license_type = ?, customer_email = ?, organization_name = ?, issued_at = ?
         WHERE transaction_id = ?`,
      )
      .run('[]', 1, 'commercial_perpetual', 'buyer@example.com', null, '2026-12-28T10:00:01.000Z', 'txn_gap')
    sqlite
      .prepare(
        `INSERT INTO license_issuance
           (transaction_id, source, short_codes, quantity, license_type, customer_email,
            organization_name, expires_at, note, claimed_at, issued_at)
         VALUES (?, 'manual', ?, 1, ?, ?, ?, ?, ?, ?, ?)`,
      )
      .run('manual-GAP', '[]', 'commercial_perpetual', 'test_user_1@example.com', null, null, 'gap', 'now', 'now')

    expect(sqlite.prepare('SELECT transaction_id, updates_until FROM license_issuance ORDER BY 1').all()).toEqual([
      { transaction_id: 'manual-GAP', updates_until: 'unset' },
      { transaction_id: 'txn_gap', updates_until: 'unset' },
    ])
  })

  it('counts a year exactly like the server code does', () => {
    for (const issuedAt of ['2026-12-31T23:59:59.999Z', '2027-02-28T00:00:00.000Z', '2028-02-29T23:59:59.999Z']) {
      expect(windowAfter({ issuedAt })).toBe(defaultUpdatesUntil(issuedAt))
    }
  })

  it('changes nothing else on any row', () => {
    const sqlite = migrated([
      { id: 'a', source: 'manual', claimedAt: '2026-10-01T00:00:00.000Z', note: 'a friend' },
      { id: 'b', expiresAt: '2029-01-01T00:00:00.000Z' },
    ])
    expect(sqlite.prepare('SELECT * FROM license_issuance ORDER BY transaction_id').all()).toMatchObject([
      { claimed_at: '2026-10-01T00:00:00.000Z', issued_at: '2026-12-20T10:00:00.000Z', note: 'a friend' },
      { claimed_at: '2026-12-20T10:00:00.000Z', expires_at: '2029-01-01T00:00:00.000Z', note: null },
    ])
  })
})
