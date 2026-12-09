/**
 * Our own downloads (release and Homebrew cask testing from David's line) stay out of `downloads`:
 * no row at write time, and the rows already in the 90-day hash window get deleted. Real SQLite, so
 * the test proves which rows the DELETE actually removes.
 */
import { describe, expect, it } from 'vitest'
import { createSqliteD1 } from '../sqlite-d1-test-helper'
import { hashCallerIp } from '../types'
import { forgetInternalDownloads, isInternalIp, parseInternalIps } from './internal-ips'

const pepper = 'test-pepper'
const ours = '198.51.100.7'
const theirs = '203.0.113.9'

async function seed(sqlite: ReturnType<typeof createSqliteD1>['sqlite'], ip: string, date: string): Promise<void> {
  const hashed = await hashCallerIp(ip, date, pepper)
  sqlite
    .prepare(
      `INSERT INTO downloads (created_at, app_version, arch, country, continent, hashed_ip, source, ua_family)
       VALUES (?, '0.63.0', 'aarch64', 'SE', 'EU', ?, 'homebrew', 'human')`,
    )
    .run(`${date}T09:15:00Z`, hashed)
}

function remaining(sqlite: ReturnType<typeof createSqliteD1>['sqlite']): number {
  return Number((sqlite.prepare('SELECT COUNT(*) AS n FROM downloads').get() as { n: number }).n)
}

describe('parseInternalIps', () => {
  it('reads a comma-separated list, trimming spaces and skipping empties', () => {
    expect(parseInternalIps(' 198.51.100.7, ,2001:db8::1 ')).toEqual(['198.51.100.7', '2001:db8::1'])
  })

  it('reads an unset secret as no internal IPs', () => {
    expect(parseInternalIps(undefined)).toEqual([])
  })
})

describe('isInternalIp', () => {
  it('matches only an exact listed IP', () => {
    expect(isInternalIp(ours, `${ours},10.0.0.1`)).toBe(true)
    expect(isInternalIp(theirs, ours)).toBe(false)
    expect(isInternalIp(ours, undefined)).toBe(false)
  })
})

describe('forgetInternalDownloads', () => {
  it("deletes our rows on every day still holding hashes, and keeps everyone else's", async () => {
    const { d1, sqlite } = createSqliteD1()
    await seed(sqlite, ours, '2026-12-09')
    await seed(sqlite, ours, '2026-11-20')
    await seed(sqlite, theirs, '2026-12-09')
    await seed(sqlite, theirs, '2026-11-20')

    const deleted = await forgetInternalDownloads(d1, { internalIps: ours, pepper, days: 90, today: '2026-12-09' })

    expect(deleted).toBe(2)
    expect(remaining(sqlite)).toBe(2)
  })

  it("leaves a row alone when our IP's hash only matches under another day's salt", async () => {
    const { d1, sqlite } = createSqliteD1()
    // Hashed with 2026-12-08's salt but stamped 2026-12-09: no real row looks like this, and the
    // per-day match is what keeps the delete from reaching across days.
    const hashed = await hashCallerIp(ours, '2026-12-08', pepper)
    sqlite
      .prepare(
        `INSERT INTO downloads (created_at, app_version, arch, country, continent, hashed_ip)
         VALUES ('2026-12-09T09:15:00Z', '0.63.0', 'aarch64', 'SE', 'EU', ?)`,
      )
      .run(hashed)

    expect(await forgetInternalDownloads(d1, { internalIps: ours, pepper, days: 90, today: '2026-12-09' })).toBe(0)
    expect(remaining(sqlite)).toBe(1)
  })

  it('stops at the window, since older rows have no hash left to match', async () => {
    const { d1, sqlite } = createSqliteD1()
    await seed(sqlite, ours, '2026-12-01')

    expect(await forgetInternalDownloads(d1, { internalIps: ours, pepper, days: 3, today: '2026-12-09' })).toBe(0)
    expect(remaining(sqlite)).toBe(1)
  })

  it('does nothing with no internal IPs configured', async () => {
    const { d1, sqlite } = createSqliteD1()
    await seed(sqlite, ours, '2026-12-09')

    expect(await forgetInternalDownloads(d1, { internalIps: undefined, pepper, days: 90, today: '2026-12-09' })).toBe(0)
    expect(remaining(sqlite)).toBe(1)
  })
})
