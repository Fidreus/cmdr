import { describe, expect, it } from 'vitest'
import { over, parseComputedColor, type Rgba } from './computed-color'

function expectColor(actual: Rgba | null, expected: Rgba, tolerance = 0.6): void {
  expect(actual).not.toBeNull()
  if (!actual) return
  for (const channel of ['r', 'g', 'b'] as const) {
    expect(Math.abs(actual[channel] - expected[channel]), `${channel} of ${JSON.stringify(actual)}`).toBeLessThan(
      tolerance,
    )
  }
  expect(actual.a).toBeCloseTo(expected.a, 3)
}

describe('parseComputedColor', () => {
  it('reads rgb() and rgba(), comma and space syntax', () => {
    expectColor(parseComputedColor('rgb(10, 20, 30)'), { r: 10, g: 20, b: 30, a: 1 })
    expectColor(parseComputedColor('rgba(10, 20, 30, 0.25)'), { r: 10, g: 20, b: 30, a: 0.25 })
    expectColor(parseComputedColor('rgb(10 20 30 / 50%)'), { r: 10, g: 20, b: 30, a: 0.5 })
    expectColor(parseComputedColor('rgb(100% 0% 50%)'), { r: 255, g: 0, b: 127.5, a: 1 })
  })

  it('reads color(srgb …), the serialization of a `color-mix(in srgb, …)`, unrounded', () => {
    expectColor(parseComputedColor('color(srgb 0.5 0.25 1)'), { r: 127.5, g: 63.75, b: 255, a: 1 }, 0.001)
    expectColor(parseComputedColor('color(srgb 1 1 1 / 0.2)'), { r: 255, g: 255, b: 255, a: 0.2 })
  })

  it('reads oklch() and oklab(), the serialization of a `color-mix(in oklch, …)`', () => {
    expectColor(parseComputedColor('oklch(0.627955 0.257683 29.2339)'), { r: 255, g: 0, b: 0, a: 1 })
    expectColor(parseComputedColor('oklch(62.7955% 0.257683 29.2339deg / 0.5)'), { r: 255, g: 0, b: 0, a: 0.5 })
    expectColor(parseComputedColor('oklab(1 0 0)'), { r: 255, g: 255, b: 255, a: 1 })
    expectColor(parseComputedColor('oklch(0 0 none)'), { r: 0, g: 0, b: 0, a: 1 })
  })

  it('clamps an out-of-gamut oklch per channel, as the engine paints it', () => {
    const vivid = parseComputedColor('oklch(0.7 0.4 150)')
    expect(vivid).not.toBeNull()
    for (const channel of [vivid?.r, vivid?.g, vivid?.b]) {
      expect(channel).toBeGreaterThanOrEqual(0)
      expect(channel).toBeLessThanOrEqual(255)
    }
  })

  it('reads hex and transparent', () => {
    expectColor(parseComputedColor('#ff000080'), { r: 255, g: 0, b: 0, a: 128 / 255 })
    expectColor(parseComputedColor('#0f0'), { r: 0, g: 255, b: 0, a: 1 })
    expectColor(parseComputedColor('transparent'), { r: 0, g: 0, b: 0, a: 0 })
  })

  it("refuses what it can't read, so the probe skips rather than guesses", () => {
    expect(parseComputedColor('color(display-p3 1 0 0)')).toBeNull()
    expect(parseComputedColor('Canvas')).toBeNull()
    expect(parseComputedColor('rgb(1, 2)')).toBeNull()
    expect(parseComputedColor('rgb(a, b, c)')).toBeNull()
    expect(parseComputedColor('')).toBeNull()
  })
})

describe('over', () => {
  it('composites a translucent layer over an opaque one', () => {
    expect(over({ r: 255, g: 0, b: 0, a: 0.25 }, { r: 0, g: 0, b: 255 })).toEqual({ r: 63.75, g: 0, b: 191.25 })
    expect(over({ r: 1, g: 2, b: 3, a: 1 }, { r: 9, g: 9, b: 9 })).toEqual({ r: 1, g: 2, b: 3 })
  })
})
