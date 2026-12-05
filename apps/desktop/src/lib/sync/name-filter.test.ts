import { describe, expect, it } from 'vitest'
import { formatNameFilter, parseNameFilter, sameNameFilter } from './name-filter'

describe('parseNameFilter', () => {
  it('reads Total Commander’s include | exclude text', () => {
    expect(parseNameFilter('*.txt;*.md | *.bak')).toEqual({ include: ['*.txt', '*.md'], exclude: ['*.bak'] })
  })

  it('splits on spaces too, and keeps a quoted pattern whole', () => {
    expect(parseNameFilter('*.jpg "My photo*" ;; *.png')).toEqual({
      include: ['*.jpg', 'My photo*', '*.png'],
      exclude: [],
    })
  })

  it('an empty field, or a lone bar, filters nothing', () => {
    expect(parseNameFilter('')).toEqual({ include: [], exclude: [] })
    expect(parseNameFilter(' | ')).toEqual({ include: [], exclude: [] })
  })

  it('takes an exclude-only filter', () => {
    expect(parseNameFilter('| *.tmp;~*')).toEqual({ include: [], exclude: ['*.tmp', '~*'] })
  })
})

describe('formatNameFilter', () => {
  it('round-trips the parse, quoting patterns with spaces', () => {
    for (const text of ['*.txt;*.md | *.bak', '"My photo*";*.png', '| *.tmp', '*.*']) {
      expect(formatNameFilter(parseNameFilter(text))).toBe(text)
    }
  })

  it('writes nothing for no filter', () => {
    expect(formatNameFilter(undefined)).toBe('')
  })
})

describe('sameNameFilter', () => {
  it('compares patterns in order', () => {
    expect(sameNameFilter({ include: ['a'] }, { include: ['a'], exclude: [] })).toBe(true)
    expect(sameNameFilter({ include: ['a', 'b'] }, { include: ['b', 'a'] })).toBe(false)
  })
})
