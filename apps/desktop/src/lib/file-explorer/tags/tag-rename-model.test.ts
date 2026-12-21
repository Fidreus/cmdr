import { describe, expect, it } from 'vitest'
import { mergeColorFor, tagColorNameKey } from './tag-rename-model'

const KNOWN = [
  { name: 'Red', color: 6 },
  { name: 'Project Alpha', color: 0 },
  { name: 'Straße', color: 4 },
]

describe('mergeColorFor', () => {
  it('takes the existing target tag color when renaming into a known tag', () => {
    expect(mergeColorFor('Archive', 'Red', KNOWN)).toBe(6)
  })

  it('matches the target by tag key: case, surrounding whitespace, and ß/ss', () => {
    expect(mergeColorFor('Archive', '  red ', KNOWN)).toBe(6)
    expect(mergeColorFor('Archive', 'STRASSE', KNOWN)).toBe(4)
  })

  it('keeps a known target without a color as color 0, which is a merge', () => {
    expect(mergeColorFor('Archive', 'project alpha', KNOWN)).toBe(0)
  })

  it('is null when the target is a new name (each file keeps its own color)', () => {
    expect(mergeColorFor('Archive', 'Brand new', KNOWN)).toBeNull()
  })

  it('is null for an empty target', () => {
    expect(mergeColorFor('Archive', '   ', KNOWN)).toBeNull()
  })

  it('is null for a respell of the same tag, which never merges', () => {
    expect(mergeColorFor('Red', 'RED', KNOWN)).toBeNull()
  })
})

describe('tagColorNameKey', () => {
  it('names the seven Finder colors with the right-click menu keys', () => {
    expect([1, 2, 3, 4, 5, 6, 7].map(tagColorNameKey)).toEqual([
      'menu.tag.gray',
      'menu.tag.green',
      'menu.tag.purple',
      'menu.tag.blue',
      'menu.tag.yellow',
      'menu.tag.red',
      'menu.tag.orange',
    ])
  })

  it('names no color and unknown indexes as none', () => {
    expect(tagColorNameKey(0)).toBe('fileExplorer.tagEditor.colorNone')
    expect(tagColorNameKey(99)).toBe('fileExplorer.tagEditor.colorNone')
  })
})
