/**
 * Error signatures: which kinds of error an automatic error report is about, the registry that counts them, and the
 * daily allowance that keeps one install's flood cheap.
 *
 * The app computes a signature from constants in its public source (`apps/desktop/src-tauri/src/logging/
 * signature.rs`) and sends only that, with a count: no template, no target, no message. The endpoint is public
 * though, so everything here is checked field by field before it's stored or put on a card.
 *
 * **D1, not KV, holds the counts.** Two reports landing together must not both read "two so far", and a KV
 * read-then-write can't promise that. {@link admitReport} decides and counts in one D1 `batch`, which D1 runs as a
 * transaction.
 */

import { isAbsent } from './types'

/** Full reports one install may send about one signature per UTC day. */
export const DAILY_REPORTS_PER_SIGNATURE = 3

/** Full automatic reports one install may send per UTC day, whatever they're about. */
export const DAILY_REPORTS_PER_INSTALL = 20

/** The shape the app mints: `e_` plus the first 10 hex characters of a SHA-256. Safe Markdown as it stands. */
const SIGNATURE_PATTERN = /^e_[0-9a-f]{10}$/

/** The app keeps at most this many kinds apart per report (`auto_dispatcher.rs`); more of them count as unsigned. */
const SIGNATURES_MAX = 20

/** Far above what a minute of errors holds. A larger claim is cut to this, so one request can't blow up a total. */
const COUNT_MAX = 100_000

/** `diag_` plus a UUID, the only install id an error report carries. */
const DIAG_ID_PATTERN = /^diag_[0-9a-f-]{36}$/

export interface SignatureCount {
  signature: string
  count: number
}

/** What a report says it's about, re-checked. */
export interface ErrorSignatures {
  /** In the order the app first raised them, each once. */
  entries: SignatureCount[]
  /** Errors with no usable signature. Any of them may be a new kind, so they never let a report be dropped as known. */
  unsigned: number
}

function count(value: unknown): number | null {
  return typeof value === 'number' && Number.isSafeInteger(value) && value > 0 ? Math.min(value, COUNT_MAX) : null
}

/**
 * The manifest's `errorSignatures`, re-checked, or null when the client sent none (an older app, or a hand-written
 * report). An entry that isn't shaped right counts as one unsigned error, never as nothing: dropping it silently could
 * make a report look like it holds only known errors.
 */
export function parseErrorSignatures(raw: unknown): ErrorSignatures | null {
  if (!raw || typeof raw !== 'object') return null
  const { entries, unsigned } = raw as Record<string, unknown>
  if (!Array.isArray(entries)) return null

  const counts = new Map<string, number>()
  let withoutSignature = count(unsigned) ?? 0
  for (const entry of entries.slice(0, SIGNATURES_MAX) as unknown[]) {
    const { signature, count: times } = (entry ?? {}) as Record<string, unknown>
    const n = count(times)
    if (typeof signature !== 'string' || !SIGNATURE_PATTERN.test(signature) || n === null) withoutSignature++
    else counts.set(signature, Math.min((counts.get(signature) ?? 0) + n, COUNT_MAX))
  }
  if (entries.length > SIGNATURES_MAX) withoutSignature++
  return {
    entries: [...counts].map(([signature, n]) => ({ signature, count: n })),
    unsigned: Math.min(withoutSignature, COUNT_MAX),
  }
}

/** The `error_reports.signatures` column read back. Null for a row without one, or from before the column. */
export function readSignaturesColumn(stored: string | null | undefined): ErrorSignatures | null {
  if (isAbsent(stored)) return null
  try {
    return parseErrorSignatures(JSON.parse(stored as string))
  } catch {
    return null
  }
}

/**
 * The name one install goes by for one UTC day: an HMAC of its diagnostics id and the day, keyed with a secret only
 * the Worker holds. D1 alone can't lead back to the id, and two days of one install can't be joined.
 */
async function dailyInstallKey(diagId: string, day: string, secret: string): Promise<string> {
  const encoder = new TextEncoder()
  const key = await crypto.subtle.importKey('raw', encoder.encode(secret), { name: 'HMAC', hash: 'SHA-256' }, false, [
    'sign',
  ])
  const mac = await crypto.subtle.sign('HMAC', key, encoder.encode(`error-report-allowance|${day}|${diagId}`))
  return [...new Uint8Array(mac)].map((b) => b.toString(16).padStart(2, '0')).join('')
}

/** One report's place in its install's day. */
export interface AllowanceSlot {
  installKey: string
  shortId: string
}

/**
 * What to do with an automatic report:
 *
 * - `store`: keep it in full. `slot` is null when nothing was counted (see {@link admitReport}).
 * - `counted`: over the day's limit. It's in the counts, and its bundle isn't kept.
 * - `already-stored`: this very report is in already, so a second copy would be a duplicate.
 */
export type Admission =
  | { outcome: 'store'; slot: AllowanceSlot | null }
  | { outcome: 'counted' }
  | { outcome: 'already-stored' }

/**
 * Count the report's signatures, once per report id. The guard reads the allowance row the LAST statement of the batch
 * writes, so a report sent again finds it there and counts nothing.
 */
const COUNT_SIGNATURES_SQL = `INSERT INTO error_signatures (signature, first_seen, last_seen, reports, errors)
   SELECT json_extract(value, '$.signature'), ?1, ?1, 1, json_extract(value, '$.count') FROM json_each(?2)
     WHERE NOT EXISTS (SELECT 1 FROM error_report_allowance WHERE install_key = ?3 AND short_id = ?4)
   ON CONFLICT (signature) DO UPDATE SET
     last_seen = excluded.last_seen, reports = reports + 1, errors = errors + excluded.errors`

/**
 * Take a slot if there's one. A report earns it while the install is under its day's total AND something in it is
 * still worth a full report: an unsigned error, or ONE signature under its own limit, so a new kind of error isn't
 * lost because a flooding one rides along. A report that got no slot is asked again when it's sent again.
 */
const TAKE_SLOT_SQL = `INSERT INTO error_report_allowance (install_key, short_id, day, signatures, stored)
   VALUES (?1, ?2, ?3, ?4, CASE WHEN
     (SELECT COUNT(*) FROM error_report_allowance WHERE install_key = ?1 AND stored = 1) < ${String(DAILY_REPORTS_PER_INSTALL)}
     AND (?5 = 1 OR EXISTS (
       SELECT 1 FROM json_each(?4) AS mine
         WHERE (SELECT COUNT(*) FROM error_report_allowance AS a, json_each(a.signatures) AS theirs
                  WHERE a.install_key = ?1 AND a.stored = 1 AND theirs.value = mine.value) < ${String(DAILY_REPORTS_PER_SIGNATURE)}
     ))
   THEN 1 ELSE 0 END)
   ON CONFLICT (install_key, short_id) DO UPDATE SET stored = excluded.stored WHERE error_report_allowance.stored = 0`

const READ_SLOT_SQL = `SELECT stored, r2_key FROM error_report_allowance WHERE install_key = ?1 AND short_id = ?2`

/**
 * Count one automatic report and say whether to keep it in full. Never throws, and stores every report it can't judge:
 * a missing table (the Worker went out before migration 0038), a D1 outage, an unset `secret`, or a manifest without a
 * valid `diagId` all cost the counting, ❌ never the report.
 */
export async function admitReport(
  db: D1Database,
  report: { shortId: string; diagId: unknown; day: string; signatures: ErrorSignatures },
  secret: string | undefined,
): Promise<Admission> {
  const { shortId, diagId, day, signatures } = report
  if (typeof diagId !== 'string' || !DIAG_ID_PATTERN.test(diagId)) return { outcome: 'store', slot: null }
  if (!secret) {
    console.warn('IP_HASH_PEPPER is not set: error reports go uncounted and unlimited until it is')
    return { outcome: 'store', slot: null }
  }

  try {
    const installKey = await dailyInstallKey(diagId, day, secret)
    const names = signatures.entries.map((entry) => entry.signature)
    const mayHoldANewKind = signatures.unsigned > 0 || names.length === 0
    const now = new Date().toISOString().slice(0, 19).replace('T', ' ')
    const results = await db.batch<{ stored: number; r2_key: string | null }>([
      db.prepare(COUNT_SIGNATURES_SQL).bind(now, JSON.stringify(signatures.entries), installKey, shortId),
      db.prepare(TAKE_SLOT_SQL).bind(installKey, shortId, day, JSON.stringify(names), mayHoldANewKind ? 1 : 0),
      db.prepare(READ_SLOT_SQL).bind(installKey, shortId),
    ])
    const row = results[2].results.at(0)
    if (row?.stored === 0) return { outcome: 'counted' }
    if (row?.r2_key) return { outcome: 'already-stored' }
    return { outcome: 'store', slot: { installKey, shortId } }
  } catch (e) {
    console.error('Error signatures: counting a report failed; storing it uncounted', e)
    return { outcome: 'store', slot: null }
  }
}

/** Give a slot back when the bundle didn't make it into R2, so an R2 outage doesn't use up the day. Never throws. */
export async function releaseSlot(db: D1Database, slot: AllowanceSlot): Promise<void> {
  try {
    await db
      .prepare(`UPDATE error_report_allowance SET stored = 0 WHERE install_key = ? AND short_id = ?`)
      .bind(slot.installKey, slot.shortId)
      .run()
  } catch (e) {
    console.error('Error signatures: giving a slot back failed', e)
  }
}

/**
 * Put the signatures on the report's outbox row, and mark its slot as filled. Apart from the row's own insert on
 * purpose, and never throwing: a missing column must not cost the report its card.
 */
export async function recordStoredSignatures(
  db: D1Database,
  report: { shortId: string; r2Key: string; signatures: ErrorSignatures; slot: AllowanceSlot | null },
): Promise<void> {
  const { shortId, r2Key, signatures, slot } = report
  try {
    await db
      .prepare(`UPDATE error_reports SET signatures = ? WHERE short_id = ? AND r2_key = ?`)
      .bind(JSON.stringify(signatures), shortId, r2Key)
      .run()
    if (!slot) return
    await db
      .prepare(`UPDATE error_report_allowance SET r2_key = ? WHERE install_key = ? AND short_id = ?`)
      .bind(r2Key, slot.installKey, slot.shortId)
      .run()
  } catch (e) {
    console.error('Error signatures: recording a stored report’s signatures failed; it gets a card of its own', e)
  }
}

/** One signature's registry entry, as the outbox reads it. */
export interface RegisteredSignature {
  signature: string
  /** Every report that held it, those past a day's limit included. */
  reports: number
  /** Its card, or null when none was filed yet. */
  issueNumber: number | null
}

/** The registry's entries for `signatures`, in their order. One the registry doesn't know has no card and no reports. */
export async function readRegistered(db: D1Database, signatures: string[]): Promise<RegisteredSignature[]> {
  const { results } = await db
    .prepare(
      `SELECT signature, reports, issue_number FROM error_signatures
         WHERE signature IN (SELECT value FROM json_each(?))`,
    )
    .bind(JSON.stringify(signatures))
    .all<{ signature: string; reports: number; issue_number: number | null }>()
  const bySignature = new Map(results.map((row) => [row.signature, row]))
  return signatures.map((signature) => {
    const row = bySignature.get(signature)
    return { signature, reports: row?.reports ?? 0, issueNumber: row?.issue_number ?? null }
  })
}

/** Remember `issueNumber` as the card of each of `signatures`. */
export async function rememberCard(db: D1Database, signatures: string[], issueNumber: number): Promise<void> {
  await db
    .prepare(`UPDATE error_signatures SET issue_number = ? WHERE signature IN (SELECT value FROM json_each(?))`)
    .bind(issueNumber, JSON.stringify(signatures))
    .run()
}
