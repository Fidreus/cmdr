import { describe, expect, it } from 'vitest'
import { paneFontPx } from './pane-font-size'

describe('paneFontPx', () => {
  it('is the pane size at the default scale', () => {
    expect(paneFontPx(1)).toBe(13)
  })

  it('keeps the fraction the rows render at', () => {
    // Regression anchor: the Full view measured at whole pixels, so at 110% it measured
    // 14 px text that renders at 14.3 px, ~2% narrow, past its 2 px pad on a long Size cell.
    expect(paneFontPx(1.1)).toBe(14.3)
    expect(paneFontPx(1.2)).toBe(15.6)
    expect(paneFontPx(1.25)).toBe(16.25)
  })

  it('rounds to 0.01 px so it stays a stable cache key', () => {
    expect(paneFontPx(1 / 3)).toBe(4.33)
  })
})
