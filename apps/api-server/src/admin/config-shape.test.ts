/**
 * `/admin/config-shape`'s raw Full Disk Access read against a REAL SQLite with every migration, fed
 * through the same INSERT `/heartbeat` runs. The mock-D1 tests in `admin-endpoints.test.ts` pin the
 * SQL's shape; this pins what it counts.
 */
import { describe, expect, it } from 'vitest'
import { app } from '../index'
import { createSqliteD1 } from '../sqlite-d1-test-helper'
import { insertHeartbeatSql } from '../telemetry/heartbeat'

type Os = 'macos' | 'linux' | 'windows' | null

function beat(
  db: ReturnType<typeof createSqliteD1>['sqlite'],
  id: string,
  at: string,
  config: object | null,
  opts: { version?: string; os?: Os } = {},
): void {
  const { version = '0.63.0', os = 'macos' } = opts
  db.prepare(insertHeartbeatSql).run(
    id,
    version,
    '26.0',
    'aarch64',
    'release',
    config === null ? null : JSON.stringify(config),
    null,
    null,
    null,
    at,
    os,
  )
}

const authHeaders = { Authorization: 'Bearer test-admin-token-secret' }

async function fullDiskAccess(sqlite: ReturnType<typeof createSqliteD1>): Promise<unknown> {
  const res = await app.request(
    '/admin/config-shape?range=all',
    { headers: authHeaders },
    { TELEMETRY_DB: sqlite.d1, ADMIN_API_TOKEN: 'test-admin-token-secret' },
  )
  expect(res.status).toBe(200)
  return (await res.json<{ fullDiskAccess: unknown }>()).fullDiskAccess
}

describe('GET /admin/config-shape fullDiskAccess', () => {
  it('counts each macOS install once, at its latest beat, split by version and grant', async () => {
    const sqlite = createSqliteD1()
    const db = sqlite.sqlite
    // Granted later: only the latest beat counts, so this is one granted install, not one of each.
    beat(db, 'anal_a', '2026-11-01 09:00:00', { fdaGranted: false })
    beat(db, 'anal_a', '2026-11-02 09:00:00', { fdaGranted: true })
    beat(db, 'anal_b', '2026-11-02 09:00:00', { fdaGranted: true })
    beat(db, 'anal_c', '2026-11-02 09:00:00', { fdaGranted: false })
    beat(db, 'anal_d', '2026-11-02 09:00:00', { fdaGranted: false }, { version: '0.62.0' })

    expect(await fullDiskAccess(sqlite)).toEqual([
      { appVersion: '0.62.0', granted: false, installs: 1 },
      { appVersion: '0.63.0', granted: false, installs: 1 },
      { appVersion: '0.63.0', granted: true, installs: 2 },
    ])
  })

  it('leaves out other OSes, beats with no OS, and configs without the flag', async () => {
    const sqlite = createSqliteD1()
    const db = sqlite.sqlite
    // Off macOS the app reports a grant nobody gave: there's nothing to grant there.
    beat(db, 'anal_linux', '2026-11-02 09:00:00', { fdaGranted: true }, { os: 'linux' })
    beat(db, 'anal_windows', '2026-11-02 09:00:00', { fdaGranted: true }, { os: 'windows' })
    // A beat from before the OS column can't be placed on macOS.
    beat(db, 'anal_no_os', '2026-11-02 09:00:00', { fdaGranted: true }, { os: null })
    beat(db, 'anal_no_flag', '2026-11-02 09:00:00', { 'theme.mode': 'dark' })
    beat(db, 'anal_no_config', '2026-11-02 09:00:00', null)
    beat(db, 'anal_mac', '2026-11-02 09:00:00', { fdaGranted: true })

    expect(await fullDiskAccess(sqlite)).toEqual([{ appVersion: '0.63.0', granted: true, installs: 1 }])
  })
})
