/**
 * Validate-parses the `propose_sync` tool's `mcp-sync` payload (
 * `crates/cmdr-tools/src/actions/sync.rs`): `{ left: { volumeId, path }, right: …, mode, options, proposal }` (`proposal` is the id the backend holds the
 * proposal under; the dialog only carries it to `sync_open`). Every field is checked, ❌
 * never `as`-cast: a malformed folder is dropped (the dialog then uses that pane's folder), an
 * unknown mode or option is left out (the dialog's default stands). Who asked (`initiator`,
 * `guard`) is `parseStartedBy`'s, in `routes/(main)/mcp-listeners.ts`.
 */

import type { CompareBy, CompareOptions, NameFilter, SyncLocation, SyncMode } from '#lib/tauri-commands/sync.js'

const MODES: readonly SyncMode[] = ['compareOnly', 'bothWays', 'updateRight', 'mirrorRight']
const COMPARE_BY: readonly CompareBy[] = ['dateAndSize', 'sizeOnly', 'content']

function record(value: unknown): Record<string, unknown> | null {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null
}

function location(value: unknown): SyncLocation | undefined {
  const raw = record(value)
  if (raw === null || typeof raw.volumeId !== 'string' || typeof raw.path !== 'string') return undefined
  if (raw.volumeId === '' || raw.path === '') return undefined
  return { volumeId: raw.volumeId, path: raw.path }
}

function strings(value: unknown): string[] | undefined {
  return Array.isArray(value) && value.every((item) => typeof item === 'string') ? value : undefined
}

function nameFilter(value: unknown): NameFilter | undefined {
  const raw = record(value)
  if (raw === null) return undefined
  const include = strings(raw.include)
  const exclude = strings(raw.exclude)
  if (include === undefined && exclude === undefined) return undefined
  return { include: include ?? [], exclude: exclude ?? [] }
}

function options(value: unknown): CompareOptions | undefined {
  const raw = record(value)
  if (raw === null) return undefined
  const out: CompareOptions = {}
  const by = COMPARE_BY.find((known) => known === raw.by)
  if (by !== undefined) out.by = by
  if (typeof raw.subfolders === 'boolean') out.subfolders = raw.subfolders
  if (typeof raw.includeHidden === 'boolean') out.includeHidden = raw.includeHidden
  if (typeof raw.ignoreHourShift === 'boolean') out.ignoreHourShift = raw.ignoreHourShift
  if (typeof raw.toleranceSecs === 'number' && Number.isFinite(raw.toleranceSecs)) out.toleranceSecs = raw.toleranceSecs
  if (typeof raw.timeOffsetSecs === 'number' && Number.isFinite(raw.timeOffsetSecs))
    out.timeOffsetSecs = raw.timeOffsetSecs
  const filter = nameFilter(raw.filter)
  if (filter !== undefined) out.filter = filter
  return Object.keys(out).length > 0 ? out : undefined
}

/** The tool's folders, mode, and options, each present only when well formed. */
export function parseSyncAsk(raw: Record<string, unknown>): {
  left?: SyncLocation
  right?: SyncLocation
  mode?: SyncMode
  options?: CompareOptions
  proposal?: string
} {
  return {
    left: location(raw.left),
    right: location(raw.right),
    mode: MODES.find((known) => known === raw.mode),
    options: options(raw.options),
    proposal: typeof raw.proposal === 'string' && raw.proposal !== '' ? raw.proposal : undefined,
  }
}
