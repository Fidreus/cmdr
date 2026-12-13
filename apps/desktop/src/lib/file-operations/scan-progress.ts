/**
 * The scan phase's honest progress: a bar and an ETA only when the total is
 * KNOWN, never a guess (umbrella #1946's rule). The running count and the rate
 * (`ScanThroughput`) show either way; this adds the rest when it can.
 *
 * The total is known in two cases: the index covers every source (the backend's
 * `expectedFilesTotal`, folders included), or the selection holds no folders, so
 * the pane's own file count IS the number of files the walk will find. With an
 * unindexed folder in it, there's no denominator until the walk ends.
 */

export interface ScanFileTotalInput {
  /** The backend's index-derived `expectedFilesTotal`, or `null` when the index
   *  doesn't cover every source. */
  indexed: number | null
  /** The selection's top-level files and folders, when the surface knows them
   *  (the setup and progress dialogs do; a queue row doesn't). */
  fileCount?: number
  folderCount?: number
}

/** How many files the walk will find, or `null` when nothing honest says. */
export function scanFileTotal({ indexed, fileCount, folderCount }: ScanFileTotalInput): number | null {
  if (indexed != null) return indexed
  if (folderCount === 0 && fileCount !== undefined && fileCount > 0) return fileCount
  return null
}

export interface ScanProgress {
  /** 0–1, or `null` for no bar. */
  fraction: number | null
  /** Whole seconds left at the current rate, or `null` when there's no total,
   *  no rate yet, or the walk has already passed the total. */
  etaSeconds: number | null
}

export function scanProgress({
  filesFound,
  total,
  filesPerSecond,
}: {
  filesFound: number
  total: number | null
  filesPerSecond: number | null
}): ScanProgress {
  if (total === null || total <= 0) return { fraction: null, etaSeconds: null }
  const fraction = Math.min(1, filesFound / total)
  const remaining = total - filesFound
  const etaSeconds =
    remaining > 0 && filesPerSecond !== null && filesPerSecond > 0 ? Math.ceil(remaining / filesPerSecond) : null
  return { fraction, etaSeconds }
}
