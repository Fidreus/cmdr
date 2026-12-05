/**
 * Stuck Renovate PRs, every three-hour tick: find the open PRs `renovate[bot]` authored in
 * `CI_HEALTH_REPO` that have been open more than {@link STUCK_AFTER_HOURS} hours or whose `CI OK`
 * is red, and keep `stuck_renovate_prs` holding exactly those. Renovate automerges on a green
 * `CI OK`, so a PR that sits is one a person has to look at.
 *
 * The digest (`report-digest.ts`) mails a row when it just got stuck (`notified_at` NULL) and then
 * at most once a day ({@link readDueStuckPrs}), so a PR that stays stuck is a daily reminder, never
 * a line in every three-hour mail.
 *
 * - **Stuck**: older than {@link STUCK_AFTER_HOURS}, or `CI OK` red. A PR already stuck stays stuck
 *   while its `CI OK` is pending: Renovate rebases its PRs, and a rerun would otherwise drop the row
 *   and re-alert as "new" on the next red.
 * - **Unstuck**: closed, merged, or young with a green `CI OK`. The row goes; nothing is mailed.
 * - **Verdicts** from check-run `status`/`conclusion` alone, never a title or a log.
 *
 * GitHub refusing a read throws, which `runCronJob` turns into the cron alarm (with the every-tick
 * grace, so a blip stays quiet). The table is left as it was, so an outage never fakes a recovery.
 */
import { ciRepo, listCheckRuns, listOpenPulls, type CheckRun } from './ci-github'
import type { Bindings } from './types'

export const RENOVATE_LOGIN = 'renovate[bot]'
/** The gate check Renovate automerges on (`ci.yml`; `main`'s ruleset requires it by this name). */
export const CI_OK_CHECK = 'CI OK'
/** Three days: Renovate's own schedule plus CI rarely needs more than a day to land a bump. */
export const STUCK_AFTER_HOURS = 72
/**
 * The daily reminder, an hour short of 24 so it lands on the same tick each day: the stamp is the
 * send's wall time, a little after the tick it went out on.
 */
export const REMINDER_AFTER_HOURS = 23

const HOUR_MS = 3_600_000
const RED_CONCLUSIONS = new Set(['failure', 'timed_out', 'startup_failure'])

export type CiOkState = 'green' | 'red' | 'pending'

/** `CI OK`'s verdict on a commit. Running, missing, cancelled, or skipped all read `pending`: nothing decided yet. */
export function ciOkState(checks: CheckRun[]): CiOkState {
  const gate = checks.find((check) => check.name === CI_OK_CHECK)
  if (!gate || gate.status !== 'completed' || gate.conclusion === null) return 'pending'
  if (gate.conclusion === 'success') return 'green'
  return RED_CONCLUSIONS.has(gate.conclusion) ? 'red' : 'pending'
}

/**
 * The names of the red checks, the gate left out when anything else failed (it only says "something
 * below me is red"). Deduplicated, in GitHub's order.
 */
export function failingChecks(checks: CheckRun[]): string[] {
  const red = [
    ...new Set(
      checks
        .filter((check) => check.status === 'completed' && RED_CONCLUSIONS.has(check.conclusion ?? ''))
        .map((check) => check.name),
    ),
  ]
  const below = red.filter((name) => name !== CI_OK_CHECK)
  return below.length ? below : red
}

/** The three-hour job. A no-op without `CI_HEALTH_REPO`. */
export async function handleStuckRenovatePrs(env: Bindings, now: Date = new Date()): Promise<void> {
  const repo = ciRepo(env)
  if (!repo) return
  const db = env.TELEMETRY_DB

  const pulls = (await listOpenPulls(env, repo)).filter((pull) => pull.user?.login === RENOVATE_LOGIN)
  const known = await db.prepare(`SELECT pr_number FROM stuck_renovate_prs`).all<{ pr_number: number }>()
  const wasStuck = new Set(known.results.map((row) => row.pr_number))

  // Read everything before writing anything, so a GitHub refusal halfway leaves the table untouched.
  const stuck = []
  for (const pull of pulls) {
    const checks = await listCheckRuns(env, repo, pull.head.sha)
    const ciOk = ciOkState(checks)
    const old = now.getTime() - Date.parse(pull.created_at) > STUCK_AFTER_HOURS * HOUR_MS
    if (old || ciOk === 'red' || (ciOk === 'pending' && wasStuck.has(pull.number))) {
      stuck.push({ pull, ciOk, failing: failingChecks(checks) })
    }
  }

  const at = now.toISOString()
  for (const { pull, ciOk, failing } of stuck) {
    await db
      .prepare(
        `INSERT INTO stuck_renovate_prs (pr_number, title, url, opened_at, ci_ok, failing_checks, stuck_since, checked_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (pr_number) DO UPDATE SET
           title = excluded.title,
           url = excluded.url,
           ci_ok = excluded.ci_ok,
           failing_checks = excluded.failing_checks,
           checked_at = excluded.checked_at`,
      )
      .bind(pull.number, pull.title, pull.html_url, pull.created_at, ciOk, JSON.stringify(failing), at, at)
      .run()
  }

  const keep = stuck.map(({ pull }) => pull.number)
  if (keep.length === 0) {
    await db.prepare(`DELETE FROM stuck_renovate_prs`).run()
  } else {
    await db
      .prepare(`DELETE FROM stuck_renovate_prs WHERE pr_number NOT IN (${keep.map(() => '?').join(', ')})`)
      .bind(...keep)
      .run()
  }
}

export interface StuckPrRow {
  pr_number: number
  title: string
  url: string
  opened_at: string
  ci_ok: CiOkState
  failing_checks: string
  stuck_since: string
  notified_at: string | null
}

/** The stuck PRs the digest on `tick` owes a line: newly stuck, or last mailed a day ago. Newest PR first. */
export async function readDueStuckPrs(db: D1Database, tick: Date): Promise<StuckPrRow[]> {
  const remindBefore = new Date(tick.getTime() - REMINDER_AFTER_HOURS * HOUR_MS).toISOString()
  const due = await db
    .prepare(
      `SELECT pr_number, title, url, opened_at, ci_ok, failing_checks, stuck_since, notified_at
         FROM stuck_renovate_prs WHERE notified_at IS NULL OR notified_at <= ? ORDER BY pr_number DESC`,
    )
    .bind(remindBefore)
    .all<StuckPrRow>()
  return due.results
}

/** Stamp the PRs a digest carried. After the send, like every other digest stamp. */
export async function stampStuckPrs(db: D1Database, prNumbers: number[], now: string): Promise<void> {
  if (prNumbers.length === 0) return
  await db
    .prepare(
      `UPDATE stuck_renovate_prs SET notified_at = ? WHERE pr_number IN (${prNumbers.map(() => '?').join(', ')})`,
    )
    .bind(now, ...prNumbers)
    .run()
}

/** `failing_checks` back to a list; a malformed value reads as none rather than breaking the digest. */
export function parseFailingChecks(json: string): string[] {
  try {
    const parsed: unknown = JSON.parse(json)
    return Array.isArray(parsed) ? parsed.filter((name): name is string => typeof name === 'string') : []
  } catch {
    return []
  }
}
