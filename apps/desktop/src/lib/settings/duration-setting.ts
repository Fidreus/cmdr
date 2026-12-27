/**
 * A `duration` setting's value: milliseconds in the store, a unit in the field that edits it,
 * and the short text the settings UI shows. Import it from `types.ts`, which re-exports this file.
 */

export type DurationUnit = 'ms' | 's' | 'min' | 'h' | 'd'

/** Milliseconds per `DurationUnit`. The one source of truth for unit scaling; UI that
    edits a `duration` setting in its display unit multiplies/divides through this. */
export const DURATION_UNIT_MS: Record<DurationUnit, number> = {
  ms: 1,
  s: 1000,
  min: 60_000,
  h: 3_600_000,
  d: 86_400_000,
}

/** ms-per-unit for `unit`, or 1 when `unit` is absent (a plain, unscaled number). */
export function durationUnitFactor(unit: DurationUnit | undefined): number {
  return unit ? DURATION_UNIT_MS[unit] : 1
}

/** Stored milliseconds → the value shown in the `unit` field (e.g. 20000 ms, `'s'` → 20). */
export function msToDurationValue(ms: number, unit: DurationUnit | undefined): number {
  return ms / durationUnitFactor(unit)
}

/** A `unit`-field value → stored milliseconds (e.g. 20, `'s'` → 20000 ms). */
export function durationValueToMs(value: number, unit: DurationUnit | undefined): number {
  return value * durationUnitFactor(unit)
}

/**
 * Render a duration SETTING's stored milliseconds for the settings UI
 * ("500ms", "20s", "5min"). Not the display formatter for ETAs and elapsed
 * time — that's `formatDuration(seconds)` in `#lib/units`.
 */
// eslint-disable-next-line cmdr/no-private-unit-format -- renders a duration SETTING's stored ms in the settings UI ("500ms"/"5min"); the display formatter is `formatDuration` in `#lib/units`
export function formatDurationSetting(ms: number): string {
  if (ms < 1000) return ms.toString() + 'ms'
  if (ms < 60000) return (ms / 1000).toString() + 's'
  if (ms < 3600000) return (ms / 60000).toString() + 'min'
  if (ms < 86400000) return (ms / 3600000).toString() + 'h'
  return (ms / 86400000).toString() + 'd'
}
