import { describe, expect, it } from 'vitest'
import type { TagRef } from '#lib/ipc/bindings.js'
import { TAG_DOT_SIZE, dotClusterWidthPx } from '../selection/tag-dots-utils'
import {
  TAGS_CELL_PART_GAP,
  TAG_PILL_BORDER,
  TAG_PILL_PADDING_X,
  isSystemColorTag,
  tagPillWidthPx,
  tagsCellDotColors,
  tagsCellLabel,
  tagsCellParts,
  tagsCellVisibleText,
  tagsCellWidthPx,
} from './tags-cell'

const tag = (name: string, color: number): TagRef => ({ name, color })
const measure = (text: string): number => text.length * 7
const pillChrome = 2 * (TAG_PILL_PADDING_X + TAG_PILL_BORDER)

describe('isSystemColorTag', () => {
  it('is true for each of Finder’s seven color names at its own color', () => {
    const seven: [string, number][] = [
      ['Gray', 1],
      ['Green', 2],
      ['Purple', 3],
      ['Blue', 4],
      ['Yellow', 5],
      ['Red', 6],
      ['Orange', 7],
    ]
    for (const [name, color] of seven) expect(isSystemColorTag(tag(name, color)), name).toBe(true)
  })

  it('accepts en-GB’s Grey, any case, and stray spaces', () => {
    expect(isSystemColorTag(tag('Grey', 1))).toBe(true)
    expect(isSystemColorTag(tag('rEd', 6))).toBe(true)
    expect(isSystemColorTag(tag(' Red ', 6))).toBe(true)
  })

  it('is false when the name and the color disagree, or the tag is colorless or named otherwise', () => {
    expect(isSystemColorTag(tag('Red', 4))).toBe(false)
    expect(isSystemColorTag(tag('Work', 6))).toBe(false)
    expect(isSystemColorTag(tag('Red', 0))).toBe(false)
    expect(isSystemColorTag(tag('Red', 99))).toBe(false)
  })
})

describe('tagsCellParts', () => {
  it('draws system color tags as dots and every other tag as a pill', () => {
    expect(tagsCellParts([tag('Red', 6), tag('Work', 0), tag('Urgent', 6)])).toEqual([
      { shape: 'dot', color: 6, name: 'Red' },
      { shape: 'pill', color: undefined, name: 'Work' },
      { shape: 'pill', color: 6, name: 'Urgent' },
    ])
  })

  it('puts the dots first and the pills after, each group in the file’s own order', () => {
    const parts = tagsCellParts([tag('Work', 0), tag('Green', 2), tag('Home', 4), tag('Red', 6)])
    expect(parts.map((p) => p.name)).toEqual(['Green', 'Red', 'Work', 'Home'])
    expect(tagsCellDotColors(parts)).toEqual([2, 6])
  })

  it('treats an out-of-range color as a neutral pill, and a missing list as no tags', () => {
    expect(tagsCellParts([tag('Odd', 99)])).toEqual([{ shape: 'pill', color: undefined, name: 'Odd' }])
    expect(tagsCellParts(undefined)).toEqual([])
    expect(tagsCellParts([])).toEqual([])
  })

  it('lists every tag however many there are', () => {
    const parts = tagsCellParts(['a', 'b', 'c', 'd', 'e'].map((n, i) => tag(n, i + 1)))
    expect(parts.map((p) => p.name)).toEqual(['a', 'b', 'c', 'd', 'e'])
  })
})

describe('tagsCellLabel and tagsCellVisibleText', () => {
  it('lists every name in the cell’s order, dots first, color tags included', () => {
    const parts = tagsCellParts([tag('Work', 0), tag('Red', 6)])
    expect(tagsCellLabel(parts)).toBe('Red, Work')
    expect(tagsCellVisibleText(parts)).toBe('Red Work')
  })
})

describe('tagsCellWidthPx', () => {
  it('is 0 for no tags', () => {
    expect(tagsCellWidthPx([], measure)).toBe(0)
  })

  it('counts a lone dot as one circle, with no word', () => {
    expect(tagsCellWidthPx(tagsCellParts([tag('Red', 6)]), measure)).toBe(TAG_DOT_SIZE)
  })

  it('counts a pill as its text plus padding and border', () => {
    expect(tagsCellWidthPx(tagsCellParts([tag('ab', 0)]), measure)).toBe(14 + pillChrome)
    expect(tagPillWidthPx('ab', measure)).toBe(14 + pillChrome)
  })

  it('adds the part gap between the cluster and a pill, and between two pills', () => {
    const parts = tagsCellParts([tag('Red', 6), tag('ab', 0), tag('cd', 3)])
    expect(tagsCellWidthPx(parts, measure)).toBe(
      dotClusterWidthPx(1) + TAGS_CELL_PART_GAP + (14 + pillChrome) + TAGS_CELL_PART_GAP + (14 + pillChrome),
    )
  })

  it('caps the dots like the Name cell: four dots are two plus a chip', () => {
    const parts = tagsCellParts([tag('Gray', 1), tag('Green', 2), tag('Purple', 3), tag('Blue', 4)])
    expect(tagsCellWidthPx(parts, measure)).toBe(dotClusterWidthPx(4))
  })
})
