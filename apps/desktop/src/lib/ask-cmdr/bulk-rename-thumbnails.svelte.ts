/**
 * The rename review's per-row thumbnails: a token minted for each row on show, and dropped the
 * moment its row leaves. The dialog decides WHEN (its `$effect` keys on the set of batches); this
 * owns what's minted. `DETAILS.md` § "The dialog owns the token lifecycle" has the why.
 */

import { mediaIndexDropThumbnailTokens, mediaIndexThumbnailToken } from '#lib/tauri-commands/index.js'
import type { ImageThumbnail } from '#lib/ipc/bindings.js'

export interface RenameThumbnails {
  /** `rowId` → what the backend can show for the row's file. */
  readonly byRow: Record<string, ImageThumbnail>
  /** Mint for the rows that arrived, and drop the tokens of those that left. */
  show: (rows: Array<{ rowId: string; sourcePath: string }>) => void
  /** Drop everything minted so far, for a closing review. */
  release: () => void
}

/** `onRowsGone` hears which rows left, in the same pass that drops their thumbnails. */
export function createRenameThumbnails(onRowsGone: (rowIds: string[]) => void): RenameThumbnails {
  let thumbnails = $state<Record<string, ImageThumbnail>>({})
  /** `rowId` → the token minted for it, so exactly the rows that leave get theirs dropped. */
  let mintedTokens: Record<string, string> = {}
  /** Monotonic id, so a late mint for a closed review can't install or leak tokens. */
  let thumbnailSeq = 0

  async function dropTokens(tokens: string[]): Promise<void> {
    if (tokens.length === 0) return
    await mediaIndexDropThumbnailTokens(tokens).catch(() => {
      // Best-effort: a failed drop only risks a stale map entry, never correctness.
    })
  }

  /**
   * Mint what the review gained and drop what it lost.
   *
   * Incremental rather than a fresh pass per batch: a job's later batches must not re-mint
   * the rows the user is already looking at, and a token has no window-close choke point, so
   * a row that leaves owes its token back right then.
   */
  async function sync(rows: Array<{ rowId: string; sourcePath: string }>, seq: number): Promise<void> {
    const present: Record<string, true> = {}
    for (const row of rows) present[row.rowId] = true
    const gone = Object.keys(thumbnails).filter((rowId) => !(rowId in present))
    if (gone.length > 0) {
      const toDrop = gone.filter((rowId) => rowId in mintedTokens).map((rowId) => mintedTokens[rowId])
      mintedTokens = withoutKeys(mintedTokens, gone)
      thumbnails = withoutKeys(thumbnails, gone)
      onRowsGone(gone)
      void dropTokens(toDrop)
    }
    const minted: Record<string, string> = {}
    const answers: Record<string, ImageThumbnail> = {}
    await Promise.all(
      rows
        .filter((row) => !(row.rowId in mintedTokens))
        .map(async (row) => {
          try {
            const answer = await mediaIndexThumbnailToken(row.sourcePath)
            if (answer.type === 'picture') minted[row.rowId] = answer.token
            answers[row.rowId] = answer
          } catch {
            // No answer → the row falls back to the neutral glyph.
          }
        }),
    )
    if (seq !== thumbnailSeq) {
      void dropTokens(Object.values(minted))
      return
    }
    mintedTokens = { ...mintedTokens, ...minted }
    thumbnails = { ...thumbnails, ...answers }
  }

  return {
    get byRow() {
      return thumbnails
    },
    show(rows) {
      void sync(rows, ++thumbnailSeq)
    },
    release() {
      thumbnailSeq += 1
      const toDrop = Object.values(mintedTokens)
      mintedTokens = {}
      void dropTokens(toDrop)
    },
  }
}

export function withoutKeys<T>(source: Record<string, T>, keys: string[]): Record<string, T> {
  return Object.fromEntries(Object.entries(source).filter(([key]) => !keys.includes(key)))
}
