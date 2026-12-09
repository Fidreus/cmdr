import { hashCallerIp } from '../types'

/**
 * Our own downloads: release and Homebrew cask testing from David's line (`brew audit` fetches every
 * arch, again and again). They look exactly like a real Mac install to the UA classifier, so on
 * 2026-12-09 they made half of the day's server downloads. `INTERNAL_IPS` (a Worker secret, comma-
 * separated exact IPs) lists the addresses they come from. `DETAILS.md` § Download tracking.
 */
export function parseInternalIps(raw: string | undefined): string[] {
  return (raw ?? '')
    .split(',')
    .map((ip) => ip.trim())
    .filter((ip) => ip.length > 0)
}

/** Whether a caller's IP is one of ours. Exact match only: a listed IP never widens to its network. */
export function isInternalIp(ip: string, raw: string | undefined): boolean {
  return parseInternalIps(raw).includes(ip)
}

/** The UTC day `offset` days before `today` (`YYYY-MM-DD`). */
function dayBefore(today: string, offset: number): string {
  return new Date(Date.parse(`${today}T00:00:00Z`) - offset * 86_400_000).toISOString().slice(0, 10)
}

/**
 * Delete the `downloads` rows our own IPs made, on every day that still holds hashes. The stored hash
 * is `hashCallerIp(ip, date, pepper)` with the UTC date as salt, so recomputing it per listed IP and
 * per day finds exactly our rows, and the pepper never leaves the Worker. Each day matches only its
 * own salt, so a delete can't reach across days. Older days have had their hashes cleared by the
 * retention sweep and stay as they are.
 *
 * Runs before the retention sweep's rollup, so the per-day distinct counts it keeps never include us,
 * and on demand from `POST /admin/downloads/forget-internal`. Idempotent. Returns how many rows went.
 */
export async function forgetInternalDownloads(
  db: D1Database,
  options: { internalIps: string | undefined; pepper: string | undefined; days: number; today: string },
): Promise<number> {
  const ips = parseInternalIps(options.internalIps)
  if (ips.length === 0) return 0

  let deleted = 0
  for (let offset = 0; offset <= options.days; offset++) {
    const day = dayBefore(options.today, offset)
    const next = dayBefore(options.today, offset - 1)
    const hashes = await Promise.all(ips.map((ip) => hashCallerIp(ip, day, options.pepper)))
    const placeholders = hashes.map((_, i) => `?${String(i + 3)}`).join(', ')
    // `created_at` is `YYYY-MM-DDTHH:MM:SSZ`, so plain text bounds select the day and keep the index.
    const result = await db
      .prepare(`DELETE FROM downloads WHERE created_at >= ?1 AND created_at < ?2 AND hashed_ip IN (${placeholders})`)
      .bind(day, next, ...hashes)
      .run()
    deleted += result.meta.changes
  }
  return deleted
}
