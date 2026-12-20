import { describe, expect, it } from 'vitest'
import type { TagRef } from '#lib/ipc/bindings.js'
import { TAG_DOT_SIZE } from '../selection/tag-dots-utils'
import {
  TAGS_CELL_DOT_GAP,
  TAGS_CELL_PART_GAP,
  tagsCellLabel,
  tagsCellParts,
  tagsCellVisibleText,
  tagsCellWidthPx,
} from './tags-cell'

const tag = (name: string, color: number): TagRef => ({ name, color })
const measure = (text: string): number => text.length * 7

describe('tagsCellParts', () => {
  it('gives a colored tag its dot color and a colorless tag none', () => {
    expect(tagsCellParts([tag('Red', 6), tag('Work', 0)])).toEqual([
      { color: 6, name: 'Red' },
      { color: undefined, name: 'Work' },
    ])
  })

  it('treats an out-of-range color as colorless, and a missing list as no tags', () => {
    expect(tagsCellParts([tag('Odd', 99)])).toEqual([{ color: undefined, name: 'Odd' }])
    expect(tagsCellParts(undefined)).toEqual([])
    expect(tagsCellParts([])).toEqual([])
  })

  it('keeps the file’s own tag order, and lists every tag however many there are', () => {
    const parts = tagsCellParts(['a', 'b', 'c', 'd', 'e'].map((n, i) => tag(n, i + 1)))
    expect(parts.map((p) => p.name)).toEqual(['a', 'b', 'c', 'd', 'e'])
  })
})

describe('tagsCellLabel and tagsCellVisibleText', () => {
  it('lists every name, colorless included', () => {
    const parts = tagsCellParts([tag('Red', 6), tag('Work', 0)])
    expect(tagsCellLabel(parts)).toBe('Red, Work')
    expect(tagsCellVisibleText(parts)).toBe('Red Work')
  })
})

describe('tagsCellWidthPx', () => {
  it('is 0 for no tags', () => {
    expect(tagsCellWidthPx([], measure)).toBe(0)
  })

  it('adds a dot and its gap only for a colored tag', () => {
    expect(tagsCellWidthPx(tagsCellParts([tag('Red', 6)]), measure)).toBe(TAG_DOT_SIZE + TAGS_CELL_DOT_GAP + 21)
    expect(tagsCellWidthPx(tagsCellParts([tag('Red', 0)]), measure)).toBe(21)
  })

  it('separates tags by the part gap', () => {
    expect(tagsCellWidthPx(tagsCellParts([tag('ab', 0), tag('cd', 0)]), measure)).toBe(14 + TAGS_CELL_PART_GAP + 14)
  })
})
