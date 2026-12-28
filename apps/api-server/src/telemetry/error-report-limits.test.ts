/**
 * The daily limits on automatic error reports, through the real route against a REAL SQLite (the production
 * migrations): what's stored, what's only counted, and what the limits must never touch.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { app } from '../index'
import { DAILY_REPORTS_PER_INSTALL, DAILY_REPORTS_PER_SIGNATURE } from '../error-signatures'
import { createSqliteD1, type SqliteD1 } from '../sqlite-d1-test-helper'
import { buildMultipart, createBindings, createR2, validMeta } from './error-report-test-helpers'

const FLOOD = 'e_aaaaaaaaaa'
const RARE = 'e_bbbbbbbbbb'
const INSTALL_1 = 'diag_11111111-1111-4111-8111-111111111111'
const INSTALL_2 = 'diag_22222222-2222-4222-8222-222222222222'

const ID_CHARS = '23456789ABCDEFGHJKMNPQRSTUVWXYZ'
let minted = 0
/** A fresh, well-formed `ERR-XXXXX`. */
function nextId(): string {
  const n = minted++
  return `ERR-AA${ID_CHARS[Math.floor(n / 961) % 31]}${ID_CHARS[Math.floor(n / 31) % 31]}${ID_CHARS[n % 31]}`
}

let db: SqliteD1
let bucket: ReturnType<typeof createR2>
let bindings: ReturnType<typeof createBindings>

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'], now: new Date('2026-12-28T10:00:00Z') })
  db = createSqliteD1()
  bucket = createR2()
  bindings = createBindings({ TELEMETRY_DB: db.d1, ERROR_REPORTS_BUCKET: bucket, IP_HASH_PEPPER: 'test-pepper' })
})

afterEach(() => {
  vi.useRealTimers()
  vi.restoreAllMocks()
})

function signed(...signatures: string[]) {
  return { entries: signatures.map((signature) => ({ signature, count: 2 })), unsigned: 0 }
}

function autoMeta(overrides: Record<string, unknown> = {}) {
  return {
    ...validMeta,
    kind: 'auto',
    id: nextId(),
    buildMode: 'release',
    diagId: INSTALL_1,
    errorSignatures: signed(FLOOD),
    ...overrides,
  }
}

async function send(meta: Record<string, unknown>, env: Record<string, unknown> = bindings): Promise<Response> {
  return await app.request(
    '/error-report',
    { method: 'POST', body: buildMultipart(new Uint8Array([1, 2, 3]), meta) },
    env,
  )
}

async function sendTimes(times: number, meta: () => Record<string, unknown>): Promise<number[]> {
  const statuses: number[] = []
  for (let i = 0; i < times; i++) statuses.push((await send(meta())).status)
  return statuses
}

function registry() {
  return db.sqlite
    .prepare(`SELECT signature, status, reports, errors, issue_number FROM error_signatures ORDER BY signature`)
    .all()
}

function storedReports(): number {
  return (db.sqlite.prepare(`SELECT COUNT(*) AS n FROM error_reports`).get() as { n: number }).n
}

describe('the limit per kind of error', () => {
  it('keeps three full reports, then only counts, and says a counted one was not stored', async () => {
    expect(await sendTimes(DAILY_REPORTS_PER_SIGNATURE, autoMeta)).toEqual([200, 200, 200])

    const refused = await send(autoMeta())

    expect(refused.status).toBe(429)
    const answer: unknown = await refused.json()
    expect(answer).toEqual({ error: expect.stringContaining('counted, not stored') as string })
    // Until the next UTC day, 14 hours on.
    expect(refused.headers.get('Retry-After')).toBe(String(14 * 60 * 60))
    expect(bucket._store.size).toBe(3)
    expect(storedReports()).toBe(3)
    expect(registry()).toEqual([{ signature: FLOOD, status: 'new', reports: 4, errors: 8, issue_number: null }])
  })

  it('starts over on the next UTC day', async () => {
    await sendTimes(4, autoMeta)
    vi.setSystemTime(new Date('2026-12-29T00:00:01Z'))
    expect((await send(autoMeta())).status).toBe(200)
  })

  it('counts each install by itself', async () => {
    await sendTimes(4, autoMeta)
    expect((await send(autoMeta({ diagId: INSTALL_2 }))).status).toBe(200)
  })

  it('keeps a report whose flooding error brings a new kind along', async () => {
    await sendTimes(4, autoMeta)
    expect((await send(autoMeta({ errorSignatures: signed(FLOOD, RARE) }))).status).toBe(200)
  })

  it('keeps a report that also holds an error without a signature, since that may be a new kind', async () => {
    await sendTimes(4, autoMeta)
    const errorSignatures = { ...signed(FLOOD), unsigned: 1 }
    expect((await send(autoMeta({ errorSignatures }))).status).toBe(200)
  })

  it('never lets two reports landing together both take the last slot', async () => {
    const answers = await Promise.all(Array.from({ length: 8 }, () => send(autoMeta())))
    expect(answers.filter((answer) => answer.status === 200)).toHaveLength(3)
  })
})

describe('the limit per install', () => {
  it('stops at 20 full reports a day, whatever they are about', async () => {
    let kind = 0
    const statuses = await sendTimes(DAILY_REPORTS_PER_INSTALL + 2, () =>
      autoMeta({ errorSignatures: signed(`e_${String(kind++).padStart(10, '0')}`) }),
    )
    expect(statuses.filter((status) => status === 200)).toHaveLength(20)
    expect(statuses.slice(20)).toEqual([429, 429])
    expect(registry(), 'the two past the limit are counted too').toHaveLength(22)
  })

  it('counts reports without any signature towards the 20', async () => {
    const unsigned = () => autoMeta({ errorSignatures: { entries: [], unsigned: 1 } })
    const statuses = await sendTimes(21, unsigned)
    expect(statuses.slice(19)).toEqual([200, 429])
  })
})

describe('what the limits leave alone', () => {
  it('never limits a hand-written report, and one uses up nothing', async () => {
    const handWritten = () => autoMeta({ kind: 'user' })
    expect(new Set(await sendTimes(25, handWritten))).toEqual(new Set([200]))
    expect(registry()).toEqual([])
    expect(await sendTimes(3, autoMeta)).toEqual([200, 200, 200])
    // And still not once the automatic allowance is gone.
    await send(autoMeta())
    expect((await send(handWritten())).status).toBe(200)
  })

  it.each([
    ['no signatures', { errorSignatures: undefined }],
    ['null signatures', { errorSignatures: null }],
    ['no install id', { diagId: undefined }],
    ['an analytics id where the install id goes', { diagId: INSTALL_1.replace('diag_', 'anal_') }],
    ['a debug build', { buildMode: 'debug' }],
  ])('stores every report with %s, as before', async (_name, overrides) => {
    expect(new Set(await sendTimes(25, () => autoMeta(overrides)))).toEqual(new Set([200]))
    expect(registry()).toEqual([])
  })
})

describe('a report sent again', () => {
  it('is not counted, stored, or queued twice, and answers with the id it has', async () => {
    const meta = autoMeta()
    await send(meta)
    const again = await send(meta)

    expect(again.status).toBe(200)
    expect(await again.json()).toEqual({ id: meta.id, amendKey: null })
    expect(bucket._store.size).toBe(1)
    expect(storedReports()).toBe(1)
    expect(registry()).toEqual([{ signature: FLOOD, status: 'new', reports: 1, errors: 2, issue_number: null }])
    expect(await sendTimes(3, autoMeta), 'the repeat took no slot').toEqual([200, 200, 429])
  })

  it('stays counted once when it was past the limit', async () => {
    await sendTimes(3, autoMeta)
    const meta = autoMeta()
    expect([(await send(meta)).status, (await send(meta)).status]).toEqual([429, 429])
    expect(registry()).toMatchObject([{ reports: 4 }])
  })

  it('still finds itself stored once its kind is used up', async () => {
    const meta = autoMeta()
    await send(meta)
    await sendTimes(3, autoMeta)
    expect((await send(meta)).status).toBe(200)
  })

  it('goes in when the first try reached the counts but not the bucket', async () => {
    const meta = autoMeta()
    expect((await sendWithoutBucket(meta)).status).toBe(500)
    expect((await send(meta)).status).toBe(200)
    expect(registry()).toMatchObject([{ reports: 1 }])
  })

  it('gives its slot back when the bucket refused it', async () => {
    await sendWithoutBucket(autoMeta())
    expect(await sendTimes(4, autoMeta)).toEqual([200, 200, 200, 429])
  })
})

/** An upload while R2 is down. */
async function sendWithoutBucket(meta: Record<string, unknown>): Promise<Response> {
  vi.spyOn(console, 'error').mockImplementation(() => {})
  const broken = { ...bucket, put: () => Promise.reject(new Error('R2 is down')) }
  return await send(meta, { ...bindings, ERROR_REPORTS_BUCKET: broken })
}

describe('what D1 holds about the install', () => {
  it('is a hash that changes every day, never the id', async () => {
    await send(autoMeta())
    vi.setSystemTime(new Date('2026-12-29T10:00:00Z'))
    await send(autoMeta())

    const rows = db.sqlite.prepare(`SELECT * FROM error_report_allowance ORDER BY day`).all() as {
      install_key: string
    }[]
    expect(rows).toHaveLength(2)
    expect(rows[0].install_key).toMatch(/^[0-9a-f]{64}$/)
    expect(rows[0].install_key).not.toBe(rows[1].install_key)
    for (const table of ['error_report_allowance', 'error_reports', 'error_signatures']) {
      const dump = JSON.stringify(db.sqlite.prepare(`SELECT * FROM ${table}`).all())
      expect(dump, table).not.toContain(INSTALL_1.slice('diag_'.length))
    }
  })

  it('is nothing at all while the secret is missing: every report is stored, none counted', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    const env = { ...bindings, IP_HASH_PEPPER: undefined }
    for (let i = 0; i < 5; i++) expect((await send(autoMeta(), env)).status).toBe(200)
    expect(db.sqlite.prepare(`SELECT * FROM error_report_allowance`).all()).toEqual([])
  })
})

describe('around migration 0037', () => {
  it('loses no report while the tables are missing', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    db = createSqliteD1({ before: '0037' })
    const env = { ...bindings, TELEMETRY_DB: db.d1 }
    for (let i = 0; i < 5; i++) {
      const answer = await send(autoMeta(), env)
      expect(answer.status).toBe(200)
      expect(await answer.json()).toEqual({ id: expect.any(String) as string, amendKey: expect.any(String) as string })
    }
    expect(bucket._store.size).toBe(5)
    expect(storedReports()).toBe(5)
  })
})
