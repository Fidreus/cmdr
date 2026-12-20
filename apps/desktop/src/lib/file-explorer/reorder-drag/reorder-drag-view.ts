/** What `ReorderDragOverlay.svelte` draws for a drag in progress. All geometry is in viewport px. */
export interface ReorderDragView {
  /** The grabbed item's words, shown on the ghost. */
  label: string
  /** The see-through copy that follows the pointer: locked to the row while over it. */
  ghost: { left: number; top: number; width: number; height: number }
  /** The pointer is over a row that takes drops. `false`: a release here cancels. */
  overTarget: boolean
  /** Where the item would land. `null` when nothing would change, or the row refuses. */
  line: { left: number; top: number; height: number } | null
  /** The row under the pointer won't take this item. */
  refused: boolean
}
