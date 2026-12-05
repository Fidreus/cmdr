/**
 * The `logWatch` section of an error report's manifest: call sites that tripped the app's log-storm
 * watchdog, and per-target counts of third-party `error` lines (`apps/desktop/src-tauri/src/logging/
 * storm_watch.rs`). Code locations and numbers only. Intake keeps a re-checked copy on the
 * `error_reports` row, so the digest and the card can show it without opening the zip.
 */

/** One call site that stormed. */
export interface LogStorm {
  /** `module::path:line`, or a frontend `FE:category`. */
  site: string
  perMinuteAtTrip: number
  suppressedLines: number
  ongoing: boolean
}

export interface ThirdPartyErrorCount {
  target: string
  count: number
}

export interface LogWatch {
  storms: LogStorm[]
  thirdPartyErrors: ThirdPartyErrorCount[]
}

/**
 * What a site or target may look like: a code identifier, the same shape the app allows before it
 * sends one. Anything else is dropped here, so a client that sends prose in these fields can't get
 * it onto a card.
 */
const NAME_PATTERN = /^[A-Za-z0-9_:.-]{1,140}$|^<other>$/
const STORMS_MAX = 20
const TARGETS_MAX = 50

function count(value: unknown): number | null {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 ? value : null
}

function name(value: unknown): string | null {
  return typeof value === 'string' && NAME_PATTERN.test(value) ? value : null
}

function parseStorm(raw: unknown): LogStorm | null {
  if (!raw || typeof raw !== 'object') return null
  const r = raw as Record<string, unknown>
  const site = name(r['site'])
  const perMinuteAtTrip = count(r['perMinuteAtTrip'])
  const suppressedLines = count(r['suppressedLines'])
  if (site === null || perMinuteAtTrip === null || suppressedLines === null) return null
  return { site, perMinuteAtTrip, suppressedLines, ongoing: r['ongoing'] === true }
}

function parseErrorCount(raw: unknown): ThirdPartyErrorCount | null {
  if (!raw || typeof raw !== 'object') return null
  const r = raw as Record<string, unknown>
  const target = name(r['target'])
  const n = count(r['count'])
  return target === null || n === null || n === 0 ? null : { target, count: n }
}

/** The first `max` entries of `list` that parse, when it's an array at all. */
function parsedList<T>(list: unknown, max: number, parse: (raw: unknown) => T | null): T[] {
  if (!Array.isArray(list)) return []
  return list
    .slice(0, max)
    .map(parse)
    .filter((entry): entry is T => entry !== null)
}

/** The section re-checked field by field, or null when the client sent none or nothing in it holds. */
export function parseLogWatch(raw: unknown): LogWatch | null {
  if (!raw || typeof raw !== 'object') return null
  const v = raw as Record<string, unknown>
  const storms = parsedList(v['storms'], STORMS_MAX, parseStorm)
  const thirdPartyErrors = parsedList(v['thirdPartyErrors'], TARGETS_MAX, parseErrorCount)
  return storms.length || thirdPartyErrors.length ? { storms, thirdPartyErrors } : null
}

/** The column value intake stores: the checked section as JSON, or null. */
export function logWatchColumn(raw: unknown): string | null {
  const parsed = parseLogWatch(raw)
  return parsed ? JSON.stringify(parsed) : null
}

/** The stored column read back, checked again (it's only ever ours, but a bad row mustn't break a digest). */
export function readLogWatchColumn(stored: string | null | undefined): LogWatch | null {
  if (!stored) return null
  try {
    return parseLogWatch(JSON.parse(stored))
  } catch {
    return null
  }
}

const numberFormat = new Intl.NumberFormat('en-US')

/** One labeled line of {@link logWatchLines}. */
export interface LogWatchLine {
  label: string
  text: string
}

/**
 * Lines for a digest card or an issue body, one per non-empty half. `code` wraps each name
 * (backticks in Markdown; the email leaves them bare and escapes the whole line).
 */
export function logWatchLines(watch: LogWatch, code: (name: string) => string): LogWatchLine[] {
  const lines: LogWatchLine[] = []
  if (watch.storms.length) {
    const storms = watch.storms.map(
      (s) =>
        `${code(s.site)} at ${numberFormat.format(s.perMinuteAtTrip)} a minute, ${numberFormat.format(s.suppressedLines)} lines held back${s.ongoing ? ', still going' : ''}`,
    )
    lines.push({ label: 'Log storms', text: storms.join('; ') })
  }
  if (watch.thirdPartyErrors.length) {
    const errors = watch.thirdPartyErrors.map((e) => `${code(e.target)} ×${numberFormat.format(e.count)}`)
    lines.push({ label: 'Third-party errors', text: errors.join(', ') })
  }
  return lines
}
