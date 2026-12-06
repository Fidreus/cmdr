/**
 * Whether the title bar's option chips fit beside the change controls, or fold into the gear.
 * Pure, so the rule is testable without a layout engine.
 */

/** Room left to drag the window by (the title bar's spacer) before the chips fold, in px. */
export const MIN_DRAG_ROOM = 48

/**
 * `free` is the spacer's width plus the right slot's (the chips or the gear, whichever is shown),
 * so the answer is the same in both states and a window at the edge never flips back and forth.
 * `chips` is the chip row's natural width, measured even while folded; 0 means not laid out yet.
 */
export function chipsFit({ free, chips }: { free: number; chips: number }): boolean {
  if (chips === 0) return true
  return free >= chips + MIN_DRAG_ROOM
}
