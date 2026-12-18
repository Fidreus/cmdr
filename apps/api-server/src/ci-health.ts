/**
 * CI health, every three-hour tick: ask GitHub how `main`'s workflows last ended and write a
 * `ci-health` ops event only when that CHANGES, so a red `main` reaches David through the digest he
 * reads (GitHub's own failure emails are off).
 *
 * - **Verdicts** (`green` / `red`): the newest run that decided something, per watched workflow
 *   ({@link WATCHED}). `success` is green; `failure`, `timed_out`, and `startup_failure` are red;
 *   anything else (cancelled, skipped, still running) is passed over, and so is a red run whose
 *   only failed jobs are hosted macOS jobs GitHub never gave a runner ({@link isLostRunnerJob}).
 *   Read from `conclusion`, `status`, and typed job fields alone, never from a title or a log line.
 * - **Silence** (`ok` / `silent`): no nightly started after its newest slot that's at least
 *   {@link NIGHTLY_MAX_DELAY_HOURS} old ({@link nightlySilent}; judged only once GitHub lists one
 *   schedule run), or `main`'s head commit is older than
 *   {@link HEAD_RUN_GRACE_HOURS} by its committer date with no `ci.yml` push run. The committer date
 *   stands in for "landed at" because GitHub doesn't expose push times; a push run appears within
 *   seconds, so an old-dated commit that just landed can't be mistaken for one without a run.
 * - **Reachability** (`ok` / `unreachable`): any read GitHub refused. One line on the way down,
 *   none on the way back (the next real change says it works). A state it couldn't read is left as
 *   it was, so an outage never fakes a recovery.
 *
 * Throws only when D1 does, which `runCronJob` turns into the usual cron alarm. A GitHub failure
 * never throws.
 */
import {
  CI_GATE_JOB,
  CiGitHubError,
  ciGet,
  ciRepo,
  listRunJobs,
  listWorkflowRuns,
  type WorkflowJob,
  type WorkflowRun,
} from './ci-github'
import { recordOpsEvent } from './ops-events'
import type { Bindings } from './types'

/** A watched workflow: whose newest decided run on `main` is one green-or-red signal. */
interface Watched {
  signal: string
  /** How the alert names it, at the start of a sentence. */
  label: string
  workflow: string
  /** Only runs from this trigger, when one workflow carries two signals. */
  event?: string
  /**
   * `ci-upkeep.yml` re-runs this signal's red runs when GitHub never gave a macOS job a runner
   * (`docs/tooling/ci.md` § Nightly full run), so a fresh red may be an attempt about to be retried.
   */
  retried?: boolean
}

/** `ci-upkeep.yml` may not exist yet; a missing file answers 404 and is skipped. */
export const WATCHED: readonly Watched[] = [
  { signal: 'main', label: 'CI on main (push)', workflow: 'ci.yml', event: 'push' },
  { signal: 'nightly', label: 'The nightly full run', workflow: 'ci.yml', event: 'schedule', retried: true },
  { signal: 'upkeep', label: 'CI upkeep', workflow: 'ci-upkeep.yml' },
  { signal: 'slow-checks', label: 'Slow checks', workflow: 'slow-checks.yml' },
  { signal: 'advisories', label: 'The advisory scan', workflow: 'advisories.yml' },
]

const VERDICTS: Readonly<Partial<Record<string, 'green' | 'red'>>> = {
  success: 'green',
  failure: 'red',
  timed_out: 'red',
  startup_failure: 'red',
}

/**
 * The nightly's schedule, exactly as `ci.yml` writes it (a test holds the two together). Only the
 * `M H * * *` shape: a daily run at one UTC minute.
 */
export const NIGHTLY_CRON = '17 15 * * *'
/**
 * How long a nightly slot waits for its run before silence counts: GitHub starts this repo's
 * schedules hours late, at worst 22.2 h so far (`docs/tooling/ci.md` § Nightly full run).
 */
export const NIGHTLY_MAX_DELAY_HOURS = 24
/** The attempt `ci-upkeep.yml` stops at: 1 lost, 2 retried hosted, 3 on the M1 (`ci.yml`'s `desktop-rust-macos`). */
export const NIGHTLY_LAST_ATTEMPT = 3
/** How long a red nightly attempt waits for `ci-upkeep.yml` to start its retry, which takes a minute or two. */
export const RETRY_GRACE_MINUTES = 15
/** A push run is created within seconds; an hour without one means GitHub dropped it or the workflow is off. */
export const HEAD_RUN_GRACE_HOURS = 1
/** Enough runs per read to see past a burst of cancelled ones. */
const RUNS_PER_READ = 20
/** The most failed job names an alert lists. */
const FAILED_JOBS_SHOWN = 5

const HOUR_MS = 3_600_000
const DAY_MS = 24 * HOUR_MS

/** {@link NIGHTLY_CRON}'s UTC minute of the day. */
function nightlySlotMinute(): number {
  const match = /^(\d+) (\d+) \* \* \*$/.exec(NIGHTLY_CRON)
  if (!match) throw new Error(`NIGHTLY_CRON isn't a daily 'M H * * *' cron: ${NIGHTLY_CRON}`)
  return Number(match[2]) * 60 + Number(match[1])
}

/** The newest nightly slot at least {@link NIGHTLY_MAX_DELAY_HOURS} old: the latest one whose run must have started by now. */
export function dueNightlySlot(now: Date): Date {
  const latest = now.getTime() - NIGHTLY_MAX_DELAY_HOURS * HOUR_MS
  const dayStart = Math.floor(latest / DAY_MS) * DAY_MS
  const slot = dayStart + nightlySlotMinute() * 60_000
  return new Date(slot <= latest ? slot : slot - DAY_MS)
}

/**
 * Whether the nightly is silent: no schedule run started after {@link dueNightlySlot}. Measured from
 * the slot, not the last start, so a late run followed by a punctual one (28.3 h apart, ops event
 * 1000170) or a cron moved to a later hour doesn't read as a missed night.
 */
export function nightlySilent(latestCreatedAt: string, now: Date): boolean {
  return Date.parse(latestCreatedAt) < dueNightlySlot(now).getTime()
}

/** What makes a job one GitHub never gave a hosted macOS runner. */
const LOST_RUNNER = { conclusion: 'cancelled', labelPrefix: 'macos-' } as const

/**
 * {@link isLostRunnerJob} as jq, which `ci-upkeep.yml`'s `retry-lost-nightly-macos` carries verbatim
 * (that job checks out no code, so it can't read a shared file; a test holds the two together).
 */
export const LOST_RUNNER_JQ = `.conclusion == "${LOST_RUNNER.conclusion}" and (.runner_id // 0) == 0 and (.steps | length) == 0 and any(.labels[]; startswith("${LOST_RUNNER.labelPrefix}"))`

/**
 * A hosted macOS job GitHub never gave a runner: `cancelled`, no runner, no steps, on a `macos-*`
 * label. A timeout has a runner and steps; a failed test isn't `cancelled`. A job read without a
 * `steps` list doesn't count, so a short read errs toward alerting.
 */
export function isLostRunnerJob(job: WorkflowJob): boolean {
  return (
    job.conclusion === LOST_RUNNER.conclusion &&
    (job.runner_id ?? 0) === 0 &&
    Array.isArray(job.steps) &&
    job.steps.length === 0 &&
    job.labels.some((label) => label.startsWith(LOST_RUNNER.labelPrefix))
  )
}

/** `2026-11-05 03:00 UTC`. */
export function utcMinute(iso: string): string {
  return `${new Date(iso).toISOString().slice(0, 16).replace('T', ' ')} UTC`
}

function shortSha(sha: string): string {
  return sha.slice(0, 7)
}

/** `commit abc1234, "fix(x): title"`, the title cut to its first line. */
function commitPhrase(run: WorkflowRun): string {
  const title = run.head_commit?.message?.split('\n')[0]?.trim()
  if (!title) return `commit ${shortSha(run.head_sha)}`
  const cut = title.length > 80 ? `${title.slice(0, 79)}…` : title
  return `commit ${shortSha(run.head_sha)}, "${cut}"`
}

/**
 * Whether the newest run is a red attempt `ci-upkeep.yml` may still re-run: it ended under
 * {@link RETRY_GRACE_MINUTES} ago and isn't the last attempt the retry makes. Its `workflow_run`
 * job starts the next attempt within a minute or two, after which the run reads as running again;
 * this covers the gap, so a tick landing in it waits for the next one instead of alerting.
 */
export function awaitingRetry(runs: WorkflowRun[], now: Date): boolean {
  const newest = runs.at(0)
  if (newest?.status !== 'completed' || newest.conclusion === null) return false
  if (VERDICTS[newest.conclusion] !== 'red') return false
  if ((newest.run_attempt ?? 1) >= NIGHTLY_LAST_ATTEMPT || !newest.updated_at) return false
  return now.getTime() - Date.parse(newest.updated_at) < RETRY_GRACE_MINUTES * 60_000
}

/** The last state seen for `signal`, then `state` saved as the new one. Returns the previous (null the first time). */
async function swapState(db: D1Database, signal: string, state: string, now: Date): Promise<string | null> {
  const previous = await db
    .prepare(`SELECT state FROM ci_health WHERE signal = ?`)
    .bind(signal)
    .first<{ state: string }>()
  const at = now.toISOString()
  await db
    .prepare(
      `INSERT INTO ci_health (signal, state, changed_at, checked_at) VALUES (?, ?, ?, ?)
       ON CONFLICT (signal) DO UPDATE SET
         changed_at = CASE WHEN ci_health.state = excluded.state THEN ci_health.changed_at ELSE excluded.changed_at END,
         state = excluded.state,
         checked_at = excluded.checked_at`,
    )
    .bind(signal, state, at, at)
    .run()
  return previous?.state ?? null
}

/**
 * A red run's job conclusions that count as failed. Unlike a run, a job its `timeout-minutes` stops
 * concludes `cancelled` (the macOS lane on nightly 49653943359), and in a red run that is the job to
 * name, so `cancelled` counts here.
 */
const FAILED_JOB: Readonly<Partial<Record<string, true>>> = {
  failure: true,
  timed_out: true,
  startup_failure: true,
  cancelled: true,
}

function isFailedJob(job: WorkflowJob): boolean {
  return job.conclusion !== null && FAILED_JOB[job.conclusion] === true
}

/**
 * Whether GitHub's lost runners alone made a run red: at least one failed job, and every one but the
 * gate (which fails because they did) a hosted macOS job that never got a runner. The same rule
 * `retry-lost-nightly-macos` retries by, so a lost-runner night that ran out of retries, or CI
 * upkeep's macOS cache warm-up losing its runner, isn't red.
 */
export function onlyLostRunners(jobs: WorkflowJob[]): boolean {
  const failed = jobs.filter((job) => isFailedJob(job) && job.name !== CI_GATE_JOB)
  return failed.length > 0 && failed.every(isLostRunnerJob)
}

/** A red run's latest-attempt jobs, or null when they can't be read (it counts as red, and the alert goes out regardless). */
async function readJobs(env: Bindings, repo: string, runId: number): Promise<WorkflowJob[] | null> {
  try {
    return await listRunJobs(env, repo, runId)
  } catch {
    return null
  }
}

interface Decided {
  run: WorkflowRun
  verdict: 'green' | 'red'
  /** A red run's jobs; null for a green run, or when they couldn't be read. */
  jobs: WorkflowJob[] | null
}

/**
 * The newest run that decided something, with its verdict, passing over a red run only lost runners
 * made red ({@link onlyLostRunners}). That costs one jobs read per red run it looks at.
 */
async function decidingRun(env: Bindings, repo: string, runs: WorkflowRun[]): Promise<Decided | null> {
  for (const run of runs) {
    if (run.status !== 'completed' || run.conclusion === null) continue
    const verdict = VERDICTS[run.conclusion]
    if (!verdict) continue
    if (verdict === 'green') return { run, verdict, jobs: null }
    const jobs = await readJobs(env, repo, run.id)
    if (jobs && onlyLostRunners(jobs)) continue
    return { run, verdict, jobs }
  }
  return null
}

function redMessage(watched: Watched, run: WorkflowRun, runJobs: WorkflowJob[] | null): string {
  const failed = (runJobs ?? []).filter(isFailedJob).map((job) => job.name)
  const shown = failed.slice(0, FAILED_JOBS_SHOWN)
  const more = failed.length > shown.length ? `, and ${String(failed.length - shown.length)} more` : ''
  const jobs = shown.length ? ` Failed: ${shown.join(', ')}${more}.` : ''
  return `${watched.label} went red on main at ${utcMinute(run.created_at)} (${commitPhrase(run)}).${jobs} Run: ${run.html_url}`
}

function greenMessage(watched: Watched, run: WorkflowRun): string {
  return `${watched.label} is back to green (${commitPhrase(run)}). Run: ${run.html_url}`
}

function nightlySilentMessage(latest: WorkflowRun, now: Date): string {
  return `No nightly full run started for the ${utcMinute(dueNightlySlot(now).toISOString())} slot in the ${String(NIGHTLY_MAX_DELAY_HOURS)} hours since (the last one started ${utcMinute(latest.created_at)}). Check that the CI workflow is enabled (gh workflow enable CI) and that its schedule is still in ci.yml.`
}

function describeFailure(e: unknown): string {
  if (e instanceof CiGitHubError) return e.message
  return `reading GitHub threw (${String(e)})`
}

/** Save `state` for `signal` and record `message(previous)` when it returns one. */
async function observe(
  env: Bindings,
  now: Date,
  signal: string,
  state: string,
  message: (previous: string | null) => Promise<string | null> | string | null,
): Promise<void> {
  const previous = await swapState(env.TELEMETRY_DB, signal, state, now)
  if (previous === state) return
  const text = await message(previous)
  if (text) await recordOpsEvent(env.TELEMETRY_DB, 'ci-health', text)
}

/** Every watched workflow's newest runs by signal, plus the first read GitHub refused (null when none did). */
async function readAllRuns(
  env: Bindings,
  repo: string,
): Promise<{ runs: Map<string, WorkflowRun[]>; failure: string | null }> {
  let failure: string | null = null
  const runs = new Map<string, WorkflowRun[]>()
  for (const watched of WATCHED) {
    try {
      const query: Record<string, string> = { branch: 'main', per_page: String(RUNS_PER_READ) }
      if (watched.event) query.event = watched.event
      const list = await listWorkflowRuns(env, repo, watched.workflow, query)
      if (list) runs.set(watched.signal, list)
    } catch (e) {
      failure ??= describeFailure(e)
    }
  }
  return { runs, failure }
}

/**
 * The nightly's silence. No schedule run on record at all means the schedule is new (or was never
 * there): nothing to measure silence from yet, so the state waits for the first run.
 */
async function observeNightlyRan(env: Bindings, now: Date, latest: WorkflowRun | undefined): Promise<void> {
  if (!latest) return
  const silent = nightlySilent(latest.created_at, now)
  await observe(env, now, 'nightly-ran', silent ? 'silent' : 'ok', (previous) => {
    if (silent) return nightlySilentMessage(latest, now)
    return previous === 'silent'
      ? `The nightly full run is running again (the last one started ${utcMinute(latest.created_at)}).`
      : null
  })
}

/** Whether `main`'s head commit has a push run. Throws a {@link CiGitHubError} when the head can't be read. */
async function observeMainRan(env: Bindings, repo: string, now: Date, pushRuns: WorkflowRun[]): Promise<void> {
  const head = await ciGet<{ sha: string; commit: { committer: { date: string } } }>(
    env,
    `/repos/${repo}/commits/main`,
    "main's head commit",
  )
  if (!head) return
  const hasRun = pushRuns.some((run) => run.head_sha === head.sha)
  const committed = head.commit.committer.date
  // Too young to judge: leave the state alone.
  if (!hasRun && now.getTime() - Date.parse(committed) <= HEAD_RUN_GRACE_HOURS * HOUR_MS) return
  await observe(env, now, 'main-ran', hasRun ? 'ok' : 'silent', (previous) => {
    if (!hasRun) {
      return `main's head commit ${shortSha(head.sha)} (committed ${utcMinute(committed)}) has no CI run after an hour, so nothing checked or deployed it. Check GitHub Actions' status page and that the CI workflow is enabled.`
    }
    return previous === 'silent' ? `main's head commit ${shortSha(head.sha)} has a CI run again.` : null
  })
}

/** The three-hour job. A no-op without `CI_HEALTH_REPO`. */
export async function handleCiHealth(env: Bindings, now: Date = new Date()): Promise<void> {
  const repo = ciRepo(env)
  if (!repo) return

  const { runs, failure: runsFailure } = await readAllRuns(env, repo)
  let failure = runsFailure

  for (const watched of WATCHED) {
    const list = runs.get(watched.signal) ?? []
    // Leave the state as it was; the next tick sees the retry running, or the red that stayed.
    if (watched.retried && awaitingRetry(list, now)) continue
    const decided = await decidingRun(env, repo, list)
    if (!decided) continue
    await observe(env, now, watched.signal, decided.verdict, (previous) => {
      if (decided.verdict === 'red') return redMessage(watched, decided.run, decided.jobs)
      return previous === 'red' ? greenMessage(watched, decided.run) : null
    })
  }

  await observeNightlyRan(env, now, runs.get('nightly')?.[0])

  const pushRuns = runs.get('main')
  if (pushRuns) {
    try {
      await observeMainRan(env, repo, now, pushRuns)
    } catch (e) {
      // Only GitHub's refusal is "couldn't check"; a D1 failure goes on to the cron alarm.
      if (!(e instanceof CiGitHubError)) throw e
      failure ??= describeFailure(e)
    }
  }

  await observe(env, now, 'github', failure ? 'unreachable' : 'ok', () =>
    failure ? `Couldn't check CI: ${failure}. CI alerts wait until GitHub answers again; the next tick retries.` : null,
  )
}
