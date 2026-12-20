import { describe, it, expect } from 'vitest'
import { createReadingTagsEta, ETA_WARMUP_MS } from './reading-tags-eta'

function scripted() {
  let t = 1_000
  const eta = createReadingTagsEta(() => t)
  return {
    at: (ms: number, done: number, total: number) => {
      t = 1_000 + ms
      return eta.push(done, total)
    },
  }
}

describe('createReadingTagsEta', () => {
  it('has no fraction while the total is unknown', () => {
    const { at } = scripted()
    expect(at(0, 0, 0)).toEqual({ fraction: null, etaSeconds: null })
  })

  it('gives no ETA in the first two seconds, however fast the first chunks went', () => {
    const { at } = scripted()
    at(0, 0, 10_000)
    const early = at(ETA_WARMUP_MS - 1, 2_000, 10_000)
    expect(early.fraction).toBe(0.2)
    expect(early.etaSeconds).toBeNull()
  })

  it('gives no ETA under one percent done, even after the warm-up', () => {
    const { at } = scripted()
    at(0, 0, 1_000_000)
    expect(at(3_000, 5_000, 1_000_000).etaSeconds).toBeNull()
  })

  it('gives an ETA once warmed up and past one percent', () => {
    const { at } = scripted()
    at(0, 0, 10_000)
    at(1_000, 1_000, 10_000)
    // 1,000 rows per second, 7,000 left.
    expect(at(3_000, 3_000, 10_000).etaSeconds).toBe(7)
  })

  it('starts over when progress goes backwards (a second sweep)', () => {
    const { at } = scripted()
    at(0, 0, 10_000)
    at(3_000, 5_000, 10_000)
    expect(at(3_100, 0, 10_000).etaSeconds).toBeNull()
  })
})
