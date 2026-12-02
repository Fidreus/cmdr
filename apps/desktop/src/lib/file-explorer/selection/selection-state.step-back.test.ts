/**
 * Stepping back through a keyboard Shift run: a Shift move against the run's direction
 * restores the rows the run touched instead of toggling the row the cursor leaves. So an
 * overshoot (⇧↓ one row too far) is fixed by one ⇧↑, and every press still changes one
 * row. Rows here are plain indices, no `..` unless a test says so.
 */
import { describe, it, expect } from 'vitest'
import { createSelectionState } from './selection-state.svelte'

type State = ReturnType<typeof createSelectionState>

/** One Shift press: returns where the cursor lands. */
function press(state: State, fromIndex: number, toIndex: number, direction: 1 | -1, overflow = false): number {
  return state.handleShiftKeyboardNavigation({ fromIndex, toIndex, overflow, direction, hasParent: false })
}

describe('stepping back through a keyboard Shift run', () => {
  it('⇧↓ 3× then ⇧↑ unselects the last row and leaves the cursor row alone', () => {
    const state = createSelectionState()
    press(state, 5, 6, 1)
    press(state, 6, 7, 1)
    press(state, 7, 8, 1)
    expect(state.getSelectedIndices()).toEqual([5, 6, 7])
    expect(press(state, 8, 7, -1)).toBe(7)
    expect(state.getSelectedIndices()).toEqual([5, 6])
  })

  it('⇧↑ 3× then ⇧↓ mirrors it', () => {
    const state = createSelectionState()
    press(state, 5, 4, -1)
    press(state, 4, 3, -1)
    press(state, 3, 2, -1)
    expect(state.getSelectedIndices()).toEqual([3, 4, 5])
    expect(press(state, 2, 3, 1)).toBe(3)
    expect(state.getSelectedIndices()).toEqual([4, 5])
  })

  it('a row the cursor sits on keeps the state it had before', () => {
    const state = createSelectionState()
    state.setSelectedIndices([8])
    press(state, 5, 6, 1)
    press(state, 6, 7, 1)
    press(state, 7, 8, 1)
    press(state, 8, 7, -1)
    expect(state.getSelectedIndices()).toEqual([5, 6, 8])
  })

  it('at the list end the first step back unselects the last row in place', () => {
    // Rows 0–2 only: the third ⇧↓ can't move, so it marks row 2 and stays.
    const state = createSelectionState()
    press(state, 0, 1, 1)
    press(state, 1, 2, 1)
    press(state, 2, 2, 1, true)
    expect(state.getSelectedIndices()).toEqual([0, 1, 2])
    expect(press(state, 2, 1, -1)).toBe(2)
    expect(state.getSelectedIndices()).toEqual([0, 1])
    expect(press(state, 2, 1, -1)).toBe(1)
    expect(state.getSelectedIndices()).toEqual([0])
  })

  it('at the list top the first step back unselects the top row in place', () => {
    const state = createSelectionState()
    press(state, 2, 1, -1)
    press(state, 1, 0, -1)
    press(state, 0, 0, -1, true)
    expect(state.getSelectedIndices()).toEqual([0, 1, 2])
    expect(press(state, 0, 1, 1)).toBe(0)
    expect(state.getSelectedIndices()).toEqual([1, 2])
  })

  it('stepping all the way back clears the run, and one more press starts a fresh one', () => {
    const state = createSelectionState()
    press(state, 5, 6, 1)
    press(state, 6, 7, 1)
    press(state, 7, 8, 1)
    press(state, 8, 7, -1)
    press(state, 7, 6, -1)
    expect(press(state, 6, 5, -1)).toBe(5)
    expect(state.getSelectedIndices()).toEqual([])
    // Past the start: plain toggle-and-fill upward from row 5.
    expect(press(state, 5, 4, -1)).toBe(4)
    expect(state.getSelectedIndices()).toEqual([5])
  })

  it('⇧PgDn then ⇧PgUp restores every row, including one selected before the run', () => {
    const state = createSelectionState()
    state.setSelectedIndices([7])
    press(state, 5, 15, 1)
    expect(state.getSelectedIndices()).toEqual([5, 6, 7, 8, 9, 10, 11, 12, 13, 14])
    expect(press(state, 15, 5, -1)).toBe(5)
    expect(state.getSelectedIndices()).toEqual([7])
  })

  it('a step back that jumps past the start restores the run, then fills on from the start', () => {
    const state = createSelectionState()
    press(state, 5, 6, 1)
    press(state, 6, 7, 1)
    press(state, 7, 8, 1)
    // ⇧PgUp by 5 rows: 7, 6, 5 restore, then the run starts over at 5 and fills 5 and 4.
    expect(press(state, 8, 3, -1)).toBe(3)
    expect(state.getSelectedIndices()).toEqual([4, 5])
  })

  it('⇧Home after ⇧End lands on the start with nothing selected', () => {
    const state = createSelectionState()
    press(state, 0, 9, 1, true)
    expect(state.getSelectedIndices()).toEqual([0, 1, 2, 3, 4, 5, 6, 7, 8, 9])
    expect(press(state, 9, 0, -1, true)).toBe(0)
    expect(state.getSelectedIndices()).toEqual([])
  })

  it('a run that starts on `..` steps back without ever selecting it', () => {
    const state = createSelectionState()
    state.handleShiftKeyboardNavigation({ fromIndex: 0, toIndex: 1, overflow: false, direction: 1, hasParent: true })
    state.handleShiftKeyboardNavigation({ fromIndex: 1, toIndex: 2, overflow: false, direction: 1, hasParent: true })
    expect(state.getSelectedIndices()).toEqual([1])
    state.handleShiftKeyboardNavigation({ fromIndex: 2, toIndex: 1, overflow: false, direction: -1, hasParent: true })
    expect(state.getSelectedIndices()).toEqual([])
  })

  it('a step back after going forward again still restores the original state', () => {
    const state = createSelectionState()
    press(state, 5, 6, 1)
    press(state, 6, 7, 1)
    press(state, 7, 6, -1)
    press(state, 6, 7, 1)
    expect(state.getSelectedIndices()).toEqual([5, 6])
    press(state, 7, 6, -1)
    press(state, 6, 5, -1)
    expect(state.getSelectedIndices()).toEqual([])
  })

  it('letting go of Shift between presses keeps the run', () => {
    const state = createSelectionState()
    press(state, 5, 6, 1)
    press(state, 6, 7, 1)
    state.clearRangeState() // what releasing Shift does (`pane-key-router.ts`)
    press(state, 7, 6, -1)
    expect(state.getSelectedIndices()).toEqual([5])
  })

  describe('a broken run toggles as before', () => {
    it('after a move without Shift', () => {
      const state = createSelectionState()
      press(state, 5, 6, 1)
      press(state, 6, 7, 1)
      // The cursor moved to 9 without Shift, so the next press isn't part of the run.
      expect(press(state, 9, 8, -1)).toBe(8)
      expect(state.getSelectedIndices()).toEqual([5, 6, 9])
    })

    it('after Space toggles a row', () => {
      const state = createSelectionState()
      press(state, 5, 6, 1)
      press(state, 6, 7, 1)
      state.toggleAt(7, false)
      press(state, 7, 6, -1)
      // Today's toggle: 7 was selected by Space, so ⇧↑ toggles it off; 6 stays.
      expect(state.getSelectedIndices()).toEqual([5, 6])
    })

    it('after the selection is replaced', () => {
      const state = createSelectionState()
      press(state, 5, 6, 1)
      press(state, 6, 7, 1)
      state.setSelectedIndices([5, 6])
      press(state, 7, 6, -1)
      expect(state.getSelectedIndices()).toEqual([5, 6, 7])
    })
  })
})
