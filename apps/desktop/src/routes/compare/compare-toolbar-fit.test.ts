import { describe, expect, it } from 'vitest'
import { chipsFit, MIN_DRAG_ROOM } from './compare-toolbar-fit'

describe('chipsFit', () => {
  it('fits when the room right of the count holds the chips plus some drag room', () => {
    expect(chipsFit({ free: 400 + MIN_DRAG_ROOM, chips: 400 })).toBe(true)
  })

  it('folds once the chips would squeeze the drag room under the minimum', () => {
    expect(chipsFit({ free: 400 + MIN_DRAG_ROOM - 1, chips: 400 })).toBe(false)
  })

  it('reads the same whether the chips or the gear sit there now, so it never flaps', () => {
    // `free` is the spacer plus whatever occupies the right slot, so it doesn't depend on which one does.
    const unfolded = { free: 100 + 300, chips: 300 }
    const foldedSameWindow = { free: 376 + 24, chips: 300 }
    expect(chipsFit(unfolded)).toBe(chipsFit(foldedSameWindow))
  })

  it('fits before anything is measured (no layout, as in tests)', () => {
    expect(chipsFit({ free: 0, chips: 0 })).toBe(true)
  })
})
