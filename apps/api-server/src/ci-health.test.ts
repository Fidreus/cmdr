/**
 * CI health against a REAL SQLite and a fake GitHub: an ops event on each green→red and red→green
 * change, on silence, and one line when GitHub can't be read, never a thrown job.
 */
/* eslint-disable-next-line no-restricted-imports -- Node-side test; reads the real workflow files. */
import { readFileSync } from 'node:fs'
import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from 'vitest'
import { createSqliteD1, type SqliteD1 } from './sqlite-d1-test-helper'
import { handleCiHealth, LOST_RUNNER_JQ, NIGHTLY_CRON, nightlySilent } from './ci-health'
import type { WorkflowJob, WorkflowRun } from './ci-github'
import type { Bindings } from './types'

const NOW = new Date('2026-11-05T12:00:00Z')
const HOUR = 3_600_000

function hoursAgo(hours: number): string {
  return new Date(NOW.getTime() - hours * HOUR).toISOString().replace(/\.\d{3}Z$/, 'Z')
}

let nextRunId = 1000

function run(conclusion: string | null, overrides: Partial<WorkflowRun> = {}): WorkflowRun {
  const id = nextRunId++
  return {
    id,
    html_url: `https://github.com/getcmdr/cmdr/actions/runs/${String(id)}`,
    head_sha: `${String(id)}abcdef0123456789`,
    event: 'push',
    status: conclusion === null ? 'in_progress' : 'completed',
    conclusion,
    created_at: hoursAgo(2),
    head_commit: { message: `fix(thing): commit ${String(id)}\n\nBody text` },
    ...overrides,
  }
}

interface FakeCi {
  /** Keyed `<workflow>` or `<workflow>:<event>`; a missing key answers 404. */
  runs: Partial<Record<string, WorkflowRun[]>>
  jobs?: Partial<Record<number, WorkflowJob[]>>
  /** `main`'s head commit; defaults to the newest `ci.yml:push` run's commit, committed 2 h ago. */
  head?: { sha: string; date: string }
  /** Answer every request with this status. */
  down?: number
}

let fetchMock: MockInstance<typeof fetch>

function fakeGitHub(ci: FakeCi) {
  fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation((input: RequestInfo | URL) => {
    const url = new URL(input as string)
    if (ci.down) return Promise.resolve(new Response('{}', { status: ci.down }))
    const workflowRuns = /^\/repos\/getcmdr\/cmdr\/actions\/workflows\/([^/]+)\/runs$/.exec(url.pathname)
    if (workflowRuns) {
      const workflow = workflowRuns[1]
      const event = url.searchParams.get('event')
      const runs = ci.runs[event ? `${workflow}:${event}` : workflow]
      if (!runs) return Promise.resolve(new Response('{"message":"Not Found"}', { status: 404 }))
      return Promise.resolve(Response.json({ total_count: runs.length, workflow_runs: runs }))
    }
    const jobs = /^\/repos\/getcmdr\/cmdr\/actions\/runs\/(\d+)\/jobs$/.exec(url.pathname)
    if (jobs) return Promise.resolve(Response.json({ jobs: ci.jobs?.[Number(jobs[1])] ?? [] }))
    if (url.pathname === '/repos/getcmdr/cmdr/commits/main') {
      const newestPush = ci.runs['ci.yml:push']?.[0]
      const head = ci.head ?? { sha: newestPush?.head_sha ?? 'deadbeef', date: hoursAgo(2) }
      return Promise.resolve(Response.json({ sha: head.sha, commit: { committer: { date: head.date } } }))
    }
    return Promise.resolve(new Response('unexpected', { status: 418 }))
  })
}

/** A healthy repo: every watched workflow green, the nightly ran 10 h ago, `main`'s head has its run. */
function healthy(overrides: Partial<FakeCi['runs']> = {}): FakeCi['runs'] {
  return {
    'ci.yml:push': [run('success')],
    'ci.yml:schedule': [run('success', { event: 'schedule', created_at: hoursAgo(10) })],
    'ci-upkeep.yml': [run('success')],
    'slow-checks.yml': [run('success', { event: 'schedule' })],
    'advisories.yml': [run('success', { event: 'schedule' })],
    ...overrides,
  }
}

let db: SqliteD1

function env(overrides: Partial<Bindings> = {}): Bindings {
  return { TELEMETRY_DB: db.d1, CI_HEALTH_REPO: 'getcmdr/cmdr', ...overrides } as Bindings
}

function opsEvents(): { kind: string; message: string }[] {
  return db.sqlite.prepare(`SELECT kind, message FROM ops_events ORDER BY id`).all() as {
    kind: string
    message: string
  }[]
}

beforeEach(() => {
  db = createSqliteD1()
})

afterEach(() => {
  vi.restoreAllMocks()
})

describe('handleCiHealth', () => {
  it('stays quiet on a first look at a green repo, and remembers it', async () => {
    fakeGitHub({ runs: healthy() })
    await handleCiHealth(env(), NOW)
    expect(opsEvents()).toEqual([])
    const states = db.sqlite.prepare(`SELECT signal, state FROM ci_health ORDER BY signal`).all()
    expect(states).toEqual([
      { signal: 'advisories', state: 'green' },
      { signal: 'github', state: 'ok' },
      { signal: 'main', state: 'green' },
      { signal: 'main-ran', state: 'ok' },
      { signal: 'nightly', state: 'green' },
      { signal: 'nightly-ran', state: 'ok' },
      { signal: 'slow-checks', state: 'green' },
      { signal: 'upkeep', state: 'green' },
    ])
  })

  it('writes one event when the nightly goes red, naming the commit, the failed jobs, and the run', async () => {
    fakeGitHub({ runs: healthy() })
    await handleCiHealth(env(), NOW)

    const red = run('failure', { event: 'schedule', created_at: hoursAgo(9) })
    fakeGitHub({
      runs: healthy({ 'ci.yml:schedule': [red] }),
      jobs: {
        [red.id]: [
          {
            name: 'Desktop (Rust) / Kani proofs',
            conclusion: 'failure',
            labels: ['ubuntu-latest'],
            completed_at: null,
          },
          { name: 'Website / Checks', conclusion: 'success', labels: ['ubuntu-latest'], completed_at: null },
          { name: 'CI OK', conclusion: 'failure', labels: ['ubuntu-latest'], completed_at: null },
        ],
      },
    })
    await handleCiHealth(env(), NOW)

    const events = opsEvents()
    expect(events).toHaveLength(1)
    expect(events[0].kind).toBe('ci-health')
    expect(events[0].message).toBe(
      `The nightly full run went red on main at 2026-11-05 03:00 UTC (commit ${red.head_sha.slice(0, 7)}, "fix(thing): commit ${String(red.id)}"). Failed: Desktop (Rust) / Kani proofs, CI OK. Run: ${red.html_url}`,
    )
  })

  it('holds a nightly that just went red while ci-upkeep may still retry it, then judges it a tick later', async () => {
    fakeGitHub({ runs: healthy() })
    await handleCiHealth(env(), NOW)

    // Attempt 1 ended five minutes ago: ci-upkeep's retry may be about to start attempt 2.
    const red = run('failure', {
      event: 'schedule',
      created_at: hoursAgo(2),
      updated_at: hoursAgo(5 / 60),
      run_attempt: 1,
    })
    const yesterday = run('success', { event: 'schedule', created_at: hoursAgo(26) })
    fakeGitHub({ runs: healthy({ 'ci.yml:schedule': [red, yesterday] }) })
    await handleCiHealth(env(), NOW)
    expect(opsEvents()).toEqual([])

    // Attempt 2 is running: the run reads as undecided, so the older verdict stands.
    const retrying = { ...red, status: 'in_progress', conclusion: null, run_attempt: 2 }
    fakeGitHub({ runs: healthy({ 'ci.yml:schedule': [retrying, yesterday] }) })
    await handleCiHealth(env(), NOW)
    expect(opsEvents()).toEqual([])

    // Nothing retried it within the grace (a real failure): red.
    fakeGitHub({ runs: healthy({ 'ci.yml:schedule': [{ ...red, updated_at: hoursAgo(0.5) }, yesterday] }) })
    await handleCiHealth(env(), NOW)
    expect(opsEvents()).toHaveLength(1)
    expect(opsEvents()[0].message).toMatch(/^The nightly full run went red on main/)
  })

  it("judges a red nightly at once on its last attempt, since ci-upkeep won't retry it again", async () => {
    fakeGitHub({ runs: healthy() })
    await handleCiHealth(env(), NOW)

    const red = run('failure', {
      event: 'schedule',
      created_at: hoursAgo(4),
      updated_at: hoursAgo(1 / 60),
      run_attempt: 3,
    })
    fakeGitHub({ runs: healthy({ 'ci.yml:schedule': [red] }) })
    await handleCiHealth(env(), NOW)
    expect(opsEvents()).toHaveLength(1)
  })

  it('judges a fresh red push run at once: only the nightly is retried', async () => {
    fakeGitHub({ runs: healthy({ 'ci.yml:push': [run('failure', { updated_at: hoursAgo(1 / 60), run_attempt: 1 })] }) })
    await handleCiHealth(env(), NOW)
    expect(opsEvents()).toHaveLength(1)
    expect(opsEvents()[0].message).toMatch(/^CI on main \(push\) went red on main/)
  })

  it('names a job its timeout cancelled among the failed ones, since GitHub concludes a timed-out job `cancelled`', async () => {
    fakeGitHub({ runs: healthy() })
    await handleCiHealth(env(), NOW)

    const red = run('failure', { event: 'schedule', created_at: hoursAgo(9) })
    fakeGitHub({
      runs: healthy({ 'ci.yml:schedule': [red] }),
      jobs: {
        [red.id]: [
          {
            name: 'Desktop (Rust, macOS) / Clippy, rustdoc, tests, module cycles',
            conclusion: 'cancelled',
            labels: ['macos-26'],
            completed_at: null,
            // A runner picked it up and ran steps: a timeout, not a lost runner.
            runner_id: 1000049185,
            steps: [{ name: 'Set up job' }],
          },
          {
            name: 'Desktop (Rust, macOS) / Lane marker',
            conclusion: 'skipped',
            labels: ['ubuntu-latest'],
            completed_at: null,
          },
          { name: 'CI OK', conclusion: 'failure', labels: ['ubuntu-latest'], completed_at: null },
        ],
      },
    })
    await handleCiHealth(env(), NOW)

    expect(opsEvents()[0].message).toContain(
      'Failed: Desktop (Rust, macOS) / Clippy, rustdoc, tests, module cycles, CI OK.',
    )
  })

  it('stays quiet while a red stays red, then says when it is back to green', async () => {
    fakeGitHub({ runs: healthy({ 'ci.yml:push': [run('failure')] }) })
    await handleCiHealth(env(), NOW)
    expect(opsEvents()).toHaveLength(1)
    expect(opsEvents()[0].message).toMatch(/^CI on main \(push\) went red on main/)

    fakeGitHub({ runs: healthy({ 'ci.yml:push': [run('timed_out')] }) })
    await handleCiHealth(env(), NOW)
    expect(opsEvents()).toHaveLength(1)

    const green = run('success')
    fakeGitHub({ runs: healthy({ 'ci.yml:push': [green] }) })
    await handleCiHealth(env(), NOW)
    expect(opsEvents()).toHaveLength(2)
    expect(opsEvents()[1].message).toBe(
      `CI on main (push) is back to green (commit ${green.head_sha.slice(0, 7)}, "fix(thing): commit ${String(green.id)}"). Run: ${green.html_url}`,
    )
  })

  it('reads past cancelled, skipped, and running runs to the newest one that decided something', async () => {
    const failed = run('failure')
    fakeGitHub({
      runs: healthy({ 'ci.yml:push': [run(null), run('cancelled'), run('skipped'), failed, run('success')] }),
      head: { sha: 'whatever', date: hoursAgo(0.1) },
    })
    await handleCiHealth(env(), NOW)
    expect(opsEvents()).toHaveLength(1)
    expect(opsEvents()[0].message).toContain(failed.html_url)
  })

  it('treats a missing workflow file as absent, not as GitHub being down', async () => {
    const runs = healthy()
    delete runs['ci-upkeep.yml']
    fakeGitHub({ runs })
    await handleCiHealth(env(), NOW)
    expect(opsEvents()).toEqual([])
    const upkeep = db.sqlite.prepare(`SELECT state FROM ci_health WHERE signal = 'upkeep'`).get()
    expect(upkeep).toBeUndefined()
  })

  it("turns a GitHub outage into one line, never a thrown job, and doesn't repeat it", async () => {
    fakeGitHub({ runs: {}, down: 502 })
    await expect(handleCiHealth(env(), NOW)).resolves.toBeUndefined()
    expect(opsEvents()).toEqual([
      {
        kind: 'ci-health',
        message:
          "Couldn't check CI: GitHub answered 502 for ci.yml runs. CI alerts wait until GitHub answers again; the next tick retries.",
      },
    ])

    await handleCiHealth(env(), NOW)
    expect(opsEvents()).toHaveLength(1)
  })

  it('never changes a state it could not read during an outage', async () => {
    fakeGitHub({ runs: healthy({ 'ci.yml:push': [run('failure')] }) })
    await handleCiHealth(env(), NOW)
    fakeGitHub({ runs: {}, down: 403 })
    await handleCiHealth(env(), NOW)
    const main = db.sqlite.prepare(`SELECT state FROM ci_health WHERE signal = 'main'`).get()
    expect(main).toEqual({ state: 'red' })
  })

  it('alerts once when no nightly started after the newest slot a day old, and again when it is back', async () => {
    // NOW is 2026-11-05 12:00, so the newest 15:17 slot at least 24 h old is 2026-11-03 15:17.
    fakeGitHub({
      runs: healthy({ 'ci.yml:schedule': [run('success', { event: 'schedule', created_at: hoursAgo(46) })] }),
    })
    await handleCiHealth(env(), NOW)
    expect(opsEvents().map((event) => event.message)).toEqual([
      'No nightly full run started for the 2026-11-03 15:17 UTC slot in the 24 hours since (the last one started 2026-11-03 14:00 UTC). Check that the CI workflow is enabled (gh workflow enable CI) and that its schedule is still in ci.yml.',
    ])

    await handleCiHealth(env(), NOW)
    expect(opsEvents()).toHaveLength(1)

    fakeGitHub({ runs: healthy() })
    await handleCiHealth(env(), NOW)
    expect(opsEvents()[1].message).toBe(
      'The nightly full run is running again (the last one started 2026-11-05 02:00 UTC).',
    )
  })

  it('says nothing about silence before the nightly has ever run (a schedule added today)', async () => {
    fakeGitHub({ runs: healthy({ 'ci.yml:schedule': [] }) })
    await handleCiHealth(env(), NOW)
    expect(opsEvents()).toEqual([])
  })

  it('stays quiet while a late nightly still started after its due slot, however long ago that was', async () => {
    // 44 h ago is 2026-11-03 16:00, after the 2026-11-03 15:17 slot: GitHub ran it late, but ran it.
    fakeGitHub({
      runs: healthy({ 'ci.yml:schedule': [run('success', { event: 'schedule', created_at: hoursAgo(44) })] }),
    })
    await handleCiHealth(env(), NOW)
    expect(opsEvents()).toEqual([])
  })

  it('passes over a run whose only failed jobs are hosted macOS jobs GitHub never gave a runner', async () => {
    fakeGitHub({ runs: healthy() })
    await handleCiHealth(env(), NOW)

    // CI upkeep runs 50279177394 and 50309382453: "Warm Rust build cache (macOS)" cancelled at 15 min, no runner.
    const lost = run('failure', { event: 'workflow_run' })
    const nightlyLost = run('failure', { event: 'schedule', created_at: hoursAgo(9), run_attempt: 3 })
    const lostJob = {
      name: 'Warm Rust build cache (macOS)',
      conclusion: 'cancelled',
      labels: ['macos-26'],
      completed_at: null,
      runner_id: 0,
      steps: [],
    }
    fakeGitHub({
      runs: healthy({
        'ci-upkeep.yml': [lost, run('success', { event: 'workflow_run' })],
        'ci.yml:schedule': [nightlyLost, run('success', { event: 'schedule', created_at: hoursAgo(30) })],
      }),
      jobs: {
        [lost.id]: [
          lostJob,
          {
            name: 'Warm E2E build cache',
            conclusion: 'success',
            labels: ['ubuntu-latest'],
            completed_at: null,
            runner_id: 7,
            steps: [{}],
          },
        ],
        // The nightly's gate fails because the lane did; it isn't a failure of its own.
        [nightlyLost.id]: [
          { ...lostJob, name: 'Desktop (Rust, macOS) / Clippy, rustdoc, tests, module cycles' },
          {
            name: 'CI OK',
            conclusion: 'failure',
            labels: ['ubuntu-latest'],
            completed_at: null,
            runner_id: 8,
            steps: [{}],
          },
        ],
      },
    })
    await handleCiHealth(env(), NOW)
    expect(opsEvents()).toEqual([])
    const states = db.sqlite.prepare(`SELECT signal, state FROM ci_health WHERE signal IN ('upkeep', 'nightly')`).all()
    expect(states).toEqual([
      { signal: 'nightly', state: 'green' },
      { signal: 'upkeep', state: 'green' },
    ])
  })

  it('still alerts when a lost macOS runner sits beside a real failure', async () => {
    const red = run('failure', { event: 'workflow_run' })
    fakeGitHub({
      runs: healthy({ 'ci-upkeep.yml': [red] }),
      jobs: {
        [red.id]: [
          {
            name: 'Warm Rust build cache (macOS)',
            conclusion: 'cancelled',
            labels: ['macos-26'],
            completed_at: null,
            runner_id: 0,
            steps: [],
          },
          {
            name: 'Warm E2E build cache',
            conclusion: 'failure',
            labels: ['ubuntu-latest'],
            completed_at: null,
            runner_id: 7,
            steps: [{}],
          },
        ],
      },
    })
    await handleCiHealth(env(), NOW)
    expect(opsEvents()).toHaveLength(1)
    expect(opsEvents()[0].message).toContain('Failed: Warm Rust build cache (macOS), Warm E2E build cache.')
  })

  it('counts a red run as red when it lists no lost job (or no jobs at all)', async () => {
    const red = run('failure', { event: 'workflow_run' })
    fakeGitHub({ runs: healthy({ 'ci-upkeep.yml': [red] }) })
    await handleCiHealth(env(), NOW)
    expect(opsEvents()).toHaveLength(1)
    expect(opsEvents()[0].message).toMatch(/^CI upkeep went red on main/)
  })

  it("alerts when main's head has had no CI run for over an hour, and not before", async () => {
    fakeGitHub({ runs: healthy(), head: { sha: 'abcdef1234567', date: hoursAgo(0.5) } })
    await handleCiHealth(env(), NOW)
    expect(opsEvents()).toEqual([])

    fakeGitHub({ runs: healthy(), head: { sha: 'abcdef1234567', date: hoursAgo(1.5) } })
    await handleCiHealth(env(), NOW)
    expect(opsEvents().map((event) => event.message)).toEqual([
      "main's head commit abcdef1 (committed 2026-11-05 10:30 UTC) has no CI run after an hour, so nothing checked or deployed it. Check GitHub Actions' status page and that the CI workflow is enabled.",
    ])

    fakeGitHub({ runs: healthy() })
    await handleCiHealth(env(), NOW)
    expect(opsEvents()[1].message).toMatch(/^main's head commit \w{7} has a CI run again\.$/)
  })

  it('is off without CI_HEALTH_REPO', async () => {
    fakeGitHub({ runs: healthy() })
    await handleCiHealth(env({ CI_HEALTH_REPO: undefined }), NOW)
    expect(fetchMock).not.toHaveBeenCalled()
  })

  it('sends the project token when there is one', async () => {
    fakeGitHub({ runs: healthy() })
    await handleCiHealth(env({ GITHUB_PROJECT_TOKEN: 'ghp_project' }), NOW)
    const init = fetchMock.mock.calls[0][1] as RequestInit
    expect((init.headers as Record<string, string>).authorization).toBe('Bearer ghp_project')
  })
})

describe('nightlySilent', () => {
  it('stays quiet on the 2026-12-18 false alert: started 12-17 08:25, cron moved to 15:17 that evening', () => {
    // The old rule fired on the 12:00 tick, 26 h after the last start.
    expect(nightlySilent('2026-12-17T08:25:25Z', new Date('2026-12-18T12:00:00Z'))).toBe(false)
  })

  it('stays quiet on ops event 1000170: runs 49347054743 → 49653943359, 28.3 h apart', () => {
    // The old rule fired on the 21:00 tick of 12-15; the next nightly started 21:39.
    expect(nightlySilent('2026-12-14T17:23:30Z', new Date('2026-12-15T21:00:00Z'))).toBe(false)
  })

  it('goes silent once a slot is a day old with no run started after it', () => {
    // The 2026-12-17 15:17 slot is due from 2026-12-18 15:17.
    expect(nightlySilent('2026-12-17T15:00:00Z', new Date('2026-12-18T15:16:00Z'))).toBe(false)
    expect(nightlySilent('2026-12-17T15:00:00Z', new Date('2026-12-18T15:18:00Z'))).toBe(true)
    expect(nightlySilent('2026-12-17T15:20:00Z', new Date('2026-12-19T15:16:00Z'))).toBe(false)
  })
})

describe('definitions shared with the workflows', () => {
  const workflow = (name: string) =>
    readFileSync(new URL(`../../../.github/workflows/${name}`, import.meta.url), 'utf8')

  it("measures silence from ci.yml's one schedule", () => {
    const crons = [...workflow('ci.yml').matchAll(/^\s*- cron: '([^']+)'/gm)].map((match) => match[1])
    expect(crons).toEqual([NIGHTLY_CRON])
  })

  it("judges a lost runner exactly as ci-upkeep.yml's retry-lost-nightly-macos does", () => {
    expect(workflow('ci-upkeep.yml')).toContain(`no_runner='${LOST_RUNNER_JQ}'`)
  })
})
