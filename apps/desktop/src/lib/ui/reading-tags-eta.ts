/**
 * The time left for a "Reading tags…" wait (a pane sorted by tags reading every row's tags),
 * from `listing-progress`'s `readingTags` ticks. One estimator, reusing the app's others: the
 * rolling rate is `ScanThroughput` (the scan phase's), the arithmetic is `scanProgress`, and the
 * smoothing is `createEtaSmoother`, so this wait reads like every other ETA. The words and the
 * duration format (`formatDuration`) stay with the caller.
 *
 * Honest ETA: none in the first `ETA_WARMUP_MS` of the wait, nor under `ETA_MIN_FRACTION` done,
 * because a rate from the first few chunks can be wildly off (a cold share's first reads).
 */

import { ScanThroughput } from '#lib/file-operations/scan-throughput.js'
import { scanProgress } from '#lib/file-operations/scan-progress.js'
import { createEtaSmoother } from '#lib/file-operations/progress-readout.js'
import { seconds } from '#lib/units/index.js'

export const ETA_WARMUP_MS = 2000
export const ETA_MIN_FRACTION = 0.01
/** Longer than the scan's 2 s window: tag chunks land in bursts, and a calm number beats a twitchy one. */
const RATE_WINDOW_MS = 5000

export interface MetadataProgress {
  /** 0–1, or `null` while the total isn't known yet (a busy bar). */
  fraction: number | null
  /** Whole seconds left, or `null` while there's no honest estimate. */
  etaSeconds: number | null
}

export interface ReadingTagsEta {
  push(done: number, total: number): MetadataProgress
  /** Starts a new wait: the next `push` is its first sample. */
  reset(): void
}

export function createReadingTagsEta(now: () => number = Date.now): ReadingTagsEta {
  let throughput = new ScanThroughput(RATE_WINDOW_MS)
  const smoother = createEtaSmoother()
  let startedAt: number | null = null
  let lastDone = 0

  function reset(): void {
    throughput = new ScanThroughput(RATE_WINDOW_MS)
    smoother.reset()
    startedAt = null
    lastDone = 0
  }

  return {
    reset,
    push(done, total) {
      // Progress that goes backwards is a different wait (a second sweep), not a slow one.
      if (done < lastDone) reset()
      lastDone = done
      const t = now()
      startedAt ??= t
      if (total <= 0) return { fraction: null, etaSeconds: null }
      const { filesPerSecond } = throughput.push({ timestampMs: t, files: done, bytes: 0 })
      const { fraction, etaSeconds } = scanProgress({ filesFound: done, total, filesPerSecond })
      const honest = t - startedAt >= ETA_WARMUP_MS && fraction !== null && fraction >= ETA_MIN_FRACTION
      const smoothed = smoother.push(honest && etaSeconds !== null ? seconds(etaSeconds) : null)
      return { fraction, etaSeconds: smoothed === null ? null : Math.ceil(smoothed) }
    },
  }
}
