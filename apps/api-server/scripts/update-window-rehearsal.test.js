import { spawn, spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { copyQuery, parseCopy, rehearse } from './update-window-rehearsal.js'

function row(overrides = {}) {
  return {
    source: 'paddle',
    claimed_at: '2026-12-20T10:00:00.000Z',
    issued_at: '2026-12-20T10:00:00.000Z',
    expires_at: null,
    note_match: 0,
    ...overrides,
  }
}
const manual = (overrides) => row({ source: 'manual', ...overrides })

const oneOfEach = [
  row(),
  row({ issued_at: null }),
  manual({ claimed_at: '2026-12-14T23:59:59.999Z' }),
  manual({ note_match: 1 }),
  manual(),
  manual({ expires_at: '2029-06-30T23:59:59.999Z' }),
]

describe('rehearse', () => {
  it('counts every kind before and after, with the windows it got', () => {
    const { kinds, problems } = rehearse(oneOfEach)

    expect(problems).toEqual([])
    const none = { forever: 0, year: 0, longer: 0, notSet: 0 }
    expect(Object.fromEntries(kinds)).toEqual({
      Purchase: { ...none, before: 1, after: 1, year: 1 },
      'Purchase, never issued': { ...none, before: 1, after: 1, notSet: 1 },
      'Hand-issued before 2026-12-15': { ...none, before: 1, after: 1, forever: 1 },
      'Hand-issued later, forever by its note': { ...none, before: 1, after: 1, forever: 1 },
      'Hand-issued later': { ...none, before: 2, after: 2, year: 1, longer: 1 },
    })
  })

  it.each([
    ['gives everyone updates forever', 'ALTER TABLE license_issuance ADD COLUMN updates_until TEXT'],
    ['fills nothing in', "ALTER TABLE license_issuance ADD COLUMN updates_until TEXT DEFAULT 'unset'"],
    [
      'loses rows',
      "ALTER TABLE license_issuance ADD COLUMN updates_until TEXT DEFAULT 'unset'; DELETE FROM license_issuance",
    ],
  ])('notices a migration that %s', (_, sql) => {
    expect(rehearse(oneOfEach, sql).problems).not.toEqual([])
  })

  it('notices a migration that changes another column', () => {
    const sql = "ALTER TABLE license_issuance ADD COLUMN updates_until TEXT DEFAULT '2027-12-20'"
    expect(rehearse([row()], sql).problems).toEqual([])
    expect(rehearse([row()], `${sql}; UPDATE license_issuance SET quantity = 5`).problems).toEqual([
      'Purchase: another column changed',
    ])
  })
})

describe('parseCopy', () => {
  it('refuses an empty copy, a copy without the columns, and anything else', () => {
    expect(() => parseCopy('[{"results":[]}]')).toThrow('empty')
    expect(() => parseCopy('[{"results":[{"source":"paddle"}]}]')).toThrow('claimed_at')
    expect(() => parseCopy('{"error":"nope"}')).toThrow('wrangler')
  })
})

describe('copyQuery', () => {
  it('asks for nothing personal', () => {
    for (const column of ['customer_email', 'organization_name', 'short_codes', 'transaction_id', 'event_id', '*']) {
      expect(copyQuery).not.toContain(column)
    }
    expect(copyQuery.match(/note/g)).toHaveLength(3)
  })
})

describe('the command', () => {
  const script = fileURLToPath(new URL('rehearse-update-windows.js', import.meta.url))
  const run = (input, ...args) => spawnSync(process.execPath, [script, ...args], { input, encoding: 'utf8' })

  it('prints counts for a copy, and stops on a broken one', () => {
    const good = run(JSON.stringify([{ results: oneOfEach }]))
    expect(good.status, good.stderr).toBe(0)
    expect(good.stdout).toContain('Hand-issued later')
    expect(good.stdout).toContain('Every license got the window it should')

    expect(run('not json').status).toBe(1)
    expect(run('', '--print-query').stdout.trim()).toBe(copyQuery)
  })

  it('waits for a copy that arrives after it started, like wrangler answers', async () => {
    const child = spawn(process.execPath, [script])
    const output = []
    child.stdout.on('data', (chunk) => output.push(chunk))
    child.stderr.on('data', (chunk) => output.push(chunk))
    const status = new Promise((resolve) => child.on('close', resolve))
    const copy = JSON.stringify([{ results: oneOfEach }])
    child.stdin.write(copy.slice(0, 20))
    await new Promise((resolve) => setImmediate(resolve))
    child.stdin.end(copy.slice(20))
    expect(await status, Buffer.concat(output).toString()).toBe(0)
  })
})
