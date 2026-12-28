/**
 * Batching log bridge that sends frontend logs to the Rust backend.
 *
 * Handles three concerns:
 * 1. Batching: collects entries for 100ms, sends in one IPC call
 * 2. Deduplication: collapses identical messages within a batch window
 * 3. Throttling: caps at 200 entries/second, warns on excess
 */

// eslint-disable-next-line cmdr/no-raw-bindings-import -- logging/store bootstrap infra: the tauri-commands barrel imports the logger (storage.ts), so wrapping here would create an import cycle
import { commands, type FrontendLogEntry } from '#lib/ipc/bindings.js'
import type { LogRecord, Sink } from '@logtape/logtape'
import { describeForLog } from './describe-for-log'
import { type LogKind, debugQuote, markLogValue } from './log-markers'
import placeholderTable from './redactor-placeholders.json'

interface PendingEntry {
  level: FrontendLogEntry['level']
  category: string
  message: string
  template: string | null
  count: number
}

const BATCH_INTERVAL_MS = 100
const MAX_ENTRIES_PER_SECOND = 200

let pendingEntries: PendingEntry[] = []
let batchTimer: ReturnType<typeof setTimeout> | null = null
let entriesThisSecond = 0
let throttleResetTimer: ReturnType<typeof setInterval> | null = null
let throttleWarningEmitted = false
let droppedCount = 0
const droppedCategoryToCountMap = new Map<string, number>()

/**
 * How a placeholder's value is written: as a `key="…"` field with the key the backend's report
 * redactor recognizes (`src-tauri/src/redact/DETAILS.md` § "Keyed path fields" and §
 * "Producer-owned identity fields"), its value marked as `kind` (`log-markers.ts`) so a report
 * hashes exactly that value. `kind: null` is an ID the redactor tokenizes by its key alone;
 * `'detail'` is external text (an error message, a server's answer, a typed error), a container
 * that `describeForLog` already marked inside, quoted once more so its spans land a depth down.
 */
interface PlaceholderField {
  key: string
  kind: LogKind | 'detail' | null
}

/**
 * Placeholder names whose values name a path or an identity, or carry external text. The table
 * lives in `redactor-placeholders.json` so `cmdr/no-unredacted-log-placeholder` reads the same
 * list: a path- or name-shaped placeholder missing from it fails lint. `log-bridge.test.ts` pins
 * every `kind` to a real `LogKind`.
 */
export const REDACTOR_KEY_BY_PLACEHOLDER = placeholderTable as Readonly<Record<string, PlaceholderField>>

/**
 * A placeholder's quoted value. A leaf is marked from its RAW string, body-escaped like Rust's
 * `{:?}` of a `LogPrivate`, so a hostile name's own reserved chars become escape text (never
 * replaced) and it hashes the same from either side.
 */
function quotedValue(part: unknown, kind: PlaceholderField['kind']): string {
  if (kind === null || kind === 'detail') return debugQuote(describeForLog(part))
  const raw = typeof part === 'string' ? part : describeForLog(part, { marks: false })
  return `"${markLogValue(kind, raw)}"`
}

function formatMessage(record: LogRecord): string {
  // LogTape message is an array of interleaved template parts and values,
  // for example ["Loading ", 42, " items"]. A tagged template carries no names, so it joins as is.
  const { message, rawMessage } = record
  const names = typeof rawMessage === 'string' ? [...rawMessage.matchAll(/\{([^{}\s]+)\}/g)].map((m) => m[1]) : []
  if (names.length * 2 + 1 !== message.length) return message.map((part) => describeForLog(part)).join('')

  let out = ''
  message.forEach((part, index) => {
    const name = index % 2 === 1 ? names[(index - 1) / 2] : undefined
    const field = name === undefined ? undefined : REDACTOR_KEY_BY_PLACEHOLDER[name]
    if (field === undefined || name === undefined) {
      out += describeForLog(part)
      return
    }
    // A template that already reads `volumeId={volumeId}` gets the quotes, not a second key.
    const keyed = out.endsWith(`${field.key}=`) || out.endsWith(`${name}=`)
    // An absent name or path names nothing: a bare `none` beats a marked "undefined" that a report hashes.
    const absent = part === undefined || part === null
    const value = absent && field.kind !== 'detail' && field.kind !== null ? 'none' : quotedValue(part, field.kind)
    out += keyed ? value : `${field.key}=${value}`
  })
  return out
}

function getCategory(record: LogRecord): string {
  // LogTape categories are arrays like ['app', 'fileExplorer']
  // Skip the 'app' root prefix, join the rest
  const parts = record.category.length > 1 ? record.category.slice(1) : record.category
  return parts.join('.')
}

/**
 * An error's message before its values went in, which the backend matches against the literals in our source to tell
 * which kind of error it is (`error-templates.json`). ❗ `rawMessage` is whatever string the call passed, so with
 * JavaScript's own interpolation it holds values too: only that match makes it safe to use.
 */
function getTemplate({ level, rawMessage }: LogRecord): string | null {
  return level === 'error' && typeof rawMessage === 'string' ? rawMessage : null
}

function mapLevel(level: string): FrontendLogEntry['level'] {
  // LogTape uses "warning", Rust log uses "warn"
  if (level === 'warning') return 'warn'
  return level as FrontendLogEntry['level']
}

function addEntry({ level, category, message, template }: FrontendLogEntry): void {
  // Check throttle
  if (entriesThisSecond >= MAX_ENTRIES_PER_SECOND) {
    droppedCount++
    droppedCategoryToCountMap.set(category, (droppedCategoryToCountMap.get(category) ?? 0) + 1)
    if (!throttleWarningEmitted) {
      throttleWarningEmitted = true
      // Schedule the warning to be sent at the next flush
      pendingEntries.push({
        level: 'warn',
        category: 'log-bridge',
        message: `Excessive frontend logging detected: entries are being dropped (>${String(MAX_ENTRIES_PER_SECOND)}/s). This may indicate a bug (infinite loop, runaway effect).`,
        template: null,
        count: 1,
      })
    }
    return
  }

  entriesThisSecond++

  // Deduplication: check if last entry in pending batch is identical
  const last = pendingEntries.at(-1)
  if (
    last &&
    last.level === level &&
    last.category === category &&
    last.message === message &&
    last.template === template
  ) {
    last.count++
    return
  }

  pendingEntries.push({ level, category, message, template, count: 1 })
  scheduleBatch()
}

function scheduleBatch(): void {
  if (batchTimer !== null) return
  batchTimer = setTimeout(() => {
    void flush()
  }, BATCH_INTERVAL_MS)
}

async function flush(): Promise<void> {
  batchTimer = null
  if (pendingEntries.length === 0) return

  const entries = pendingEntries
  pendingEntries = []

  // Update the throttle warning with the actual dropped count and the categories that
  // dominated, so the offending feature is identifiable without reproducing the burst.
  if (droppedCount > 0) {
    const warningIdx = entries.findIndex((e) => e.category === 'log-bridge' && e.level === 'warn')
    if (warningIdx >= 0) {
      const topCategories = [...droppedCategoryToCountMap.entries()]
        .sort((a, b) => b[1] - a[1])
        .slice(0, 3)
        .map(([category, count]) => `${category} ×${String(count)}`)
        .join(', ')
      entries[warningIdx].message =
        `Excessive frontend logging detected: ${String(droppedCount)} entries dropped in the last second (top: ${topCategories}). This may indicate a bug (infinite loop, runaway effect).`
    }
    droppedCount = 0
    droppedCategoryToCountMap.clear()
    throttleWarningEmitted = false
  }

  // Format entries for IPC
  const ipcEntries: FrontendLogEntry[] = entries.map((e) => ({
    level: e.level,
    category: e.category,
    message: e.count > 1 ? `${e.message} (×${String(e.count)}, deduplicated)` : e.message,
    template: e.template,
  }))

  try {
    await commands.batchFeLogs(ipcEntries)
  } catch {
    // Backend not available (app shutting down, or early startup). Silently drop.
  }
}

/** LogTape sink that batches and sends logs to the Rust backend. */
export function getTauriBridgeSink(): Sink {
  return (record: LogRecord): void => {
    const level = mapLevel(record.level)
    const category = getCategory(record)
    const message = formatMessage(record)
    addEntry({ level, category, message, template: getTemplate(record) })
  }
}

/** Start the per-second throttle reset timer. Call once at init. */
export function startBridge(): void {
  if (throttleResetTimer !== null) return
  throttleResetTimer = setInterval(() => {
    entriesThisSecond = 0
  }, 1000)

  // Flush remaining logs when the page unloads
  window.addEventListener('beforeunload', () => {
    void flush()
  })
}

/** Stop the bridge (for cleanup in tests). */
export function stopBridge(): void {
  if (throttleResetTimer !== null) {
    clearInterval(throttleResetTimer)
    throttleResetTimer = null
  }
  if (batchTimer !== null) {
    clearTimeout(batchTimer)
    batchTimer = null
  }
  pendingEntries = []
  entriesThisSecond = 0
  droppedCount = 0
  droppedCategoryToCountMap.clear()
  throttleWarningEmitted = false
}
