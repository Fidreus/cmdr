/**
 * Stuck Renovate PRs against a REAL SQLite and a fake GitHub: which PRs count as stuck, and, driven
 * through the real digest tick after tick, that a stuck PR is mailed once when it gets stuck, then
 * at most daily, and never again in the three-hourly mails between.
 */
import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from 'vitest'
import { createSqliteD1, type SqliteD1 } from './sqlite-d1-test-helper'
import { failingChecks, handleStuckRenovatePrs } from './renovate-prs'
import { handleReportDigest } from './report-digest'
import type { CheckRun, OpenPull } from './ci-github'
import type { Bindings } from './types'

const mockSend = vi.hoisted(() => vi.fn<typeof import('./email/send').sendEmail>(() => Promise.resolve()))
vi.mock('./email/send', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./email/send')>()),
  sendEmail: mockSend,
}))

const START = new Date('2026-12-01T03:00:00Z')
const HOUR = 3_600_000

function at(hoursAfterStart: number): Date {
  return new Date(START.getTime() + hoursAfterStart * HOUR)
}

function pull(number: number, openedHoursBeforeStart: number, overrides: Partial<OpenPull> = {}): OpenPull {
  return {
    number,
    title: `chore(deps): update thing ${String(number)}`,
    html_url: `https://github.com/getcmdr/cmdr/pull/${String(number)}`,
    created_at: at(-openedHoursBeforeStart).toISOString(),
    user: { login: 'renovate[bot]' },
    head: { sha: `sha${String(number)}` },
    ...overrides,
  }
}

function check(name: string, conclusion: string | null): CheckRun {
  return { name, status: conclusion === null ? 'in_progress' : 'completed', conclusion }
}

const GREEN = [check('CI OK', 'success'), check('Desktop (Rust) / Checks', 'success')]
const RED = [
  check('CI OK', 'failure'),
  check('Light lane / Checks', 'failure'),
  check('Commit the regenerated files, signed', 'failure'),
  check('Deploy website', 'skipped'),
]

interface FakeRepo {
  pulls: OpenPull[]
  /** Keyed by head SHA; a missing one has no checks yet. */
  checks: Partial<Record<string, CheckRun[]>>
  down?: number
}

let fetchMock: MockInstance<typeof fetch>

function fakeGitHub(repo: FakeRepo): void {
  fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation((input: RequestInfo | URL) => {
    const url = new URL(input as string)
    if (repo.down) return Promise.resolve(new Response('{}', { status: repo.down }))
    if (url.pathname === '/repos/getcmdr/cmdr/pulls') return Promise.resolve(Response.json(repo.pulls))
    const checks = /^\/repos\/getcmdr\/cmdr\/commits\/([^/]+)\/check-runs$/.exec(url.pathname)
    if (checks) {
      const runs = repo.checks[checks[1]] ?? []
      return Promise.resolve(Response.json({ total_count: runs.length, check_runs: runs }))
    }
    return Promise.resolve(new Response('unexpected', { status: 418 }))
  })
}

let db: SqliteD1

function env(overrides: Partial<Bindings> = {}): Bindings {
  return {
    TELEMETRY_DB: db.d1,
    CI_HEALTH_REPO: 'getcmdr/cmdr',
    CRASH_NOTIFICATION_EMAIL: 'test_user_3@example.com',
    SMTP2GO_API_KEY: 'test-smtp2go-key',
    ...overrides,
  } as Bindings
}

function stuckNumbers(): number[] {
  return (
    db.sqlite.prepare(`SELECT pr_number FROM stuck_renovate_prs ORDER BY pr_number`).all() as { pr_number: number }[]
  ).map((row) => row.pr_number)
}

/** One three-hour tick: the job, then the digest. Returns the digest's HTML, or null when nothing was mailed. */
async function tick(hoursAfterStart: number): Promise<{ subject: string; html: string } | null> {
  mockSend.mockClear()
  const when = at(hoursAfterStart)
  vi.useFakeTimers({ now: when, toFake: ['Date'] })
  try {
    await handleStuckRenovatePrs(env(), when)
    await handleReportDigest(env(), when)
  } finally {
    vi.useRealTimers()
  }
  const payload = mockSend.mock.lastCall?.[1]
  return payload ? { subject: payload.subject, html: payload.html } : null
}

beforeEach(() => {
  db = createSqliteD1()
  mockSend.mockClear()
})

afterEach(() => {
  vi.restoreAllMocks()
})

describe('which Renovate PRs are stuck', () => {
  it('counts one open more than three days, and one whose CI OK is red, and nothing else', async () => {
    fakeGitHub({
      pulls: [pull(10, 80), pull(11, 5), pull(12, 5), pull(13, 100, { user: { login: 'test_user_1' } }), pull(14, 70)],
      checks: { sha10: GREEN, sha11: RED, sha12: GREEN, sha14: GREEN },
    })
    await handleStuckRenovatePrs(env(), START)
    expect(stuckNumbers()).toEqual([10, 11])
  })

  it('does nothing without CI_HEALTH_REPO', async () => {
    fakeGitHub({ pulls: [pull(10, 80)], checks: {} })
    await handleStuckRenovatePrs(env({ CI_HEALTH_REPO: undefined }), START)
    expect(fetchMock).not.toHaveBeenCalled()
    expect(stuckNumbers()).toEqual([])
  })

  it('keeps a stuck PR stuck while its CI reruns, and lets it go once a young one is green or it closes', async () => {
    fakeGitHub({ pulls: [pull(11, 5), pull(12, 80)], checks: { sha11: RED, sha12: GREEN } })
    await handleStuckRenovatePrs(env(), START)
    expect(stuckNumbers()).toEqual([11, 12])

    fakeGitHub({ pulls: [pull(11, 5), pull(12, 80)], checks: { sha11: [check('CI OK', null)], sha12: GREEN } })
    await handleStuckRenovatePrs(env(), at(3))
    expect(stuckNumbers()).toEqual([11, 12])

    fakeGitHub({ pulls: [pull(11, 5)], checks: { sha11: GREEN } })
    await handleStuckRenovatePrs(env(), at(6))
    expect(stuckNumbers()).toEqual([])
  })

  it('throws when GitHub refuses, leaving the table as it was', async () => {
    fakeGitHub({ pulls: [pull(11, 5)], checks: { sha11: RED } })
    await handleStuckRenovatePrs(env(), START)

    fakeGitHub({ pulls: [], checks: {}, down: 403 })
    await expect(handleStuckRenovatePrs(env(), at(3))).rejects.toThrow('GitHub answered 403')
    expect(stuckNumbers()).toEqual([11])
  })

  it('names the checks below the gate, and the gate only when nothing else failed', () => {
    expect(failingChecks(RED)).toEqual(['Light lane / Checks', 'Commit the regenerated files, signed'])
    expect(failingChecks([check('CI OK', 'failure'), check('Lane', 'success')])).toEqual(['CI OK'])
    expect(failingChecks(GREEN)).toEqual([])
  })
})

describe('in the digest', () => {
  it('mails a PR the tick it gets stuck, with its number, title, age, failing checks, and link', async () => {
    fakeGitHub({ pulls: [pull(1599, 30)], checks: { sha1599: RED } })
    const mail = await tick(0)

    expect(mail?.subject).toBe('Cmdr digest: 1 stuck Renovate PR in the past 3h (2026-12-01 03:00 UTC)')
    expect(mail?.html).toContain(
      '<a href="https://github.com/getcmdr/cmdr/pull/1599" style="color: #2563eb;">#1599</a>',
    )
    expect(mail?.html).toContain('open 30 hours')
    expect(mail?.html).toContain('chore(deps): update thing 1599')
    expect(mail?.html).toContain('Failing: Light lane / Checks, Commit the regenerated files, signed.')
    expect(mail?.html).toContain('Stuck Renovate PRs are only here, not on the reports board.')
  })

  it('says an old PR is stuck on age when its CI is green, in days', async () => {
    fakeGitHub({ pulls: [pull(1600, 100)], checks: { sha1600: GREEN } })
    const mail = await tick(0)
    expect(mail?.html).toContain('open four days')
    expect(mail?.html).toContain('Open more than three days with a green CI OK, yet still not merged.')
  })

  it('mails a PR that stays stuck once, then once a day, and sends nothing between', async () => {
    fakeGitHub({ pulls: [pull(1599, 30)], checks: { sha1599: RED } })
    expect(await tick(0)).not.toBeNull()

    for (const hours of [3, 6, 9, 12, 15, 18, 21]) expect(await tick(hours)).toBeNull()

    const reminder = await tick(24)
    expect(reminder?.html).toContain('#1599')
    expect(reminder?.html).toContain('still stuck, since 2026-12-01')

    expect(await tick(27)).toBeNull()
  })

  it('mails a newly stuck PR on its own, and leaves out the one already mailed today', async () => {
    fakeGitHub({ pulls: [pull(1599, 30)], checks: { sha1599: RED } })
    await tick(0)

    fakeGitHub({ pulls: [pull(1599, 30), pull(1601, 2)], checks: { sha1599: RED, sha1601: RED } })
    const mail = await tick(3)
    expect(mail?.subject).toContain('1 stuck Renovate PR')
    expect(mail?.html).toContain('#1601')
    expect(mail?.html).not.toContain('#1599')
  })

  it('stays quiet when a stuck PR merges', async () => {
    fakeGitHub({ pulls: [pull(1599, 30)], checks: { sha1599: RED } })
    await tick(0)

    fakeGitHub({ pulls: [], checks: {} })
    expect(await tick(3)).toBeNull()
    expect(stuckNumbers()).toEqual([])
  })

  it("doesn't repeat a stuck PR in a digest that goes out for something else", async () => {
    fakeGitHub({ pulls: [pull(1599, 30)], checks: { sha1599: RED } })
    await tick(0)

    db.sqlite.prepare(`INSERT INTO ops_events (kind, message) VALUES ('eviction', 'Evicted.')`).run()
    const mail = await tick(3)
    expect(mail?.subject).toBe('Cmdr digest: 1 ops alert in the past 3h (2026-12-01 06:00 UTC)')
    expect(mail?.html).not.toContain('#1599')
  })

  it('leaves a stuck PR unstamped when the send fails, so the next tick retries it', async () => {
    fakeGitHub({ pulls: [pull(1599, 30)], checks: { sha1599: RED } })
    mockSend.mockRejectedValueOnce(new Error('SMTP2Go refused'))
    await handleStuckRenovatePrs(env(), START)
    await expect(handleReportDigest(env(), START)).rejects.toThrow('SMTP2Go refused')

    expect((await tick(3))?.html).toContain('#1599')
  })
})
