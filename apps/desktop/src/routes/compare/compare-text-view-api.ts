/**
 * What the pane may call on `CompareTextView` through `bind:this`. In a `.ts` file, since the
 * typed lint can't resolve a type exported from a `.svelte` module into a call.
 */
export interface CompareTextViewApi {
  /** Scrolls so `row` is centered where it can be; returns the top row that gives. */
  scrollToRow: (row: number) => number
  /** Whether the very first row is itself part of a change. */
  startsWithChange: () => Promise<boolean>
  /** The 1-based lines the change starting at `row` covers, or `null` when its rows never arrived. */
  changeLines: (row: number) => Promise<{ from: number; to: number } | null>
  focus: () => void
}
