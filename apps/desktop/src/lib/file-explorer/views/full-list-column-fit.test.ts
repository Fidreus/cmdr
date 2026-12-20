/**
 * Which Full-view columns a row draws: the tab's toggles narrowed to what the rows
 * carry (`wantedColumns`), then to what fits (`fitFullListColumns`): `FIT_DROP_ORDER`
 * drops Attributes, then Tags, then the date, then Ext, so the Name column keeps
 * `FULL_NAME_MIN_WIDTH` (scaled with text size). Size and Git always stay. The widths
 * below are the real app's at 100 % text size (icon 16, Ext ~40, Size ~70, date ~95),
 * measured in the demo build.
 */
import { describe, it, expect } from 'vitest'
import { fitFullListColumns, FULL_NAME_MIN_WIDTH, wantedColumns } from './full-list-column-fit'
import { DEFAULT_VISIBLE, TOGGLEABLE_COLUMNS, type ColumnId, type VisibleColumns } from './full-list-column-model'

const typical = { git: 28, ext: 40, tags: 60, size: 70, date: 95, attributes: 80 }
const defaultWanted = new Set<ColumnId>(['name', 'ext', 'size', 'date'])
const everything = new Set<ColumnId>(['name', 'ext', 'tags', 'size', 'date', 'attributes'])

const fit = (rowAreaWidth: number, overrides: Partial<Parameters<typeof fitFullListColumns>[0]> = {}) =>
  [
    ...fitFullListColumns({
      rowAreaWidth,
      iconWidth: 16,
      wanted: defaultWanted,
      widths: typical,
      scale: 1,
      ...overrides,
    }),
  ].sort()

const sorted = (...columns: ColumnId[]) => [...columns].sort()

describe('wantedColumns', () => {
  const wanted = (overrides: Partial<Parameters<typeof wantedColumns>[0]> = {}) => [
    ...wantedColumns({
      visible: DEFAULT_VISIBLE,
      hasDates: true,
      hasSizes: true,
      showExtensionInName: false,
      git: false,
      ...overrides,
    }),
  ]

  it('defaults to today’s Name, Ext, Size, and date, in column order', () => {
    expect(wanted()).toEqual(['name', 'ext', 'size', 'date'])
  })

  it('adds Tags and Attributes in their slots when visible', () => {
    expect(wanted({ visible: new Set(TOGGLEABLE_COLUMNS), git: true })).toEqual([
      'name',
      'git',
      'ext',
      'tags',
      'size',
      'date',
      'attributes',
    ])
  })

  it('drops a toggled-off column and keeps Name when everything is off', () => {
    const none: VisibleColumns = new Set()
    expect(wanted({ visible: none })).toEqual(['name', 'ext'])
    expect(wanted({ visible: none, showExtensionInName: true })).toEqual(['name'])
  })

  it('never wants a track its rows can’t fill', () => {
    expect(wanted({ hasDates: false })).toEqual(['name', 'ext', 'size'])
    expect(wanted({ hasSizes: false })).toEqual(['name', 'ext', 'date'])
  })
})

describe('fitFullListColumns', () => {
  it('keeps every column in a wide pane', () => {
    expect(fit(800)).toEqual(sorted(...defaultWanted))
    // A 950 px window split 50/50: the full layout, untouched.
    expect(fit(470)).toEqual(sorted(...defaultWanted))
  })

  it('drops the date first as the pane narrows', () => {
    expect(fit(320)).toEqual(sorted('name', 'ext', 'size'))
  })

  it('then drops Ext, leaving icon, Name, and Size', () => {
    expect(fit(240)).toEqual(sorted('name', 'size'))
  })

  it('drops Attributes, then Tags, then the date, then Ext', () => {
    // chrome 24 + icon 16 + ext 40 + tags 60 + size 70 + date 95 + attributes 80 + six 8 px gaps = 433.
    const allFit = 433 + FULL_NAME_MIN_WIDTH
    const at = (width: number) => fit(width, { wanted: everything })
    expect(at(allFit)).toEqual(sorted(...everything))
    expect(at(allFit - 1)).toEqual(sorted('name', 'ext', 'tags', 'size', 'date'))
    expect(at(allFit - 88)).toEqual(sorted('name', 'ext', 'tags', 'size', 'date'))
    expect(at(allFit - 89)).toEqual(sorted('name', 'ext', 'size', 'date'))
    expect(at(allFit - 89 - 68)).toEqual(sorted('name', 'ext', 'size'))
    expect(at(200)).toEqual(sorted('name', 'size'))
  })

  it('drops a column exactly when Name would fall under its minimum', () => {
    // chrome 24 + icon 16 + ext 40 + size 70 + date 95 + four 8 px gaps = 277, plus Name's minimum.
    const allFit = 277 + FULL_NAME_MIN_WIDTH
    expect(fit(allFit)).toContain('date')
    expect(fit(allFit - 1)).not.toContain('date')
  })

  it('counts the Git column against the Name width, and never drops it', () => {
    const allFit = 277 + FULL_NAME_MIN_WIDTH
    const withGit = new Set<ColumnId>([...defaultWanted, 'git'])
    expect(fit(allFit, { wanted: withGit })).toEqual(sorted('name', 'git', 'ext', 'size'))
    expect(fit(100, { wanted: withGit })).toEqual(sorted('name', 'git', 'size'))
  })

  it('scales the Name minimum with text size', () => {
    const at150 = { ...typical, ext: 60, size: 105, date: 143 }
    expect(fit(470, { iconWidth: 24, widths: at150, scale: 1.5 })).not.toContain('date')
    expect(fit(800, { iconWidth: 24, widths: at150, scale: 1.5 })).toEqual(sorted(...defaultWanted))
  })

  it('keeps everything wanted while the pane is unmeasured', () => {
    expect(fit(0, { wanted: everything })).toEqual(sorted(...everything))
  })

  it('spends a missing date’s width on Ext before dropping it', () => {
    // chrome 24 + icon 16 + ext 40 + size 70 + three 8 px gaps = 174, plus Name's minimum.
    const extFits = 174 + FULL_NAME_MIN_WIDTH
    const noDates = new Set<ColumnId>(['name', 'ext', 'size'])
    expect(fit(extFits, { wanted: noDates })).toContain('ext')
    expect(fit(extFits - 1, { wanted: noDates })).not.toContain('ext')
  })

  it('fits a share list (no dates, no sizes) against icon and Ext alone', () => {
    // chrome 24 + icon 16 + ext 40 + two 8 px gaps = 96, plus Name's minimum.
    const extFits = 96 + FULL_NAME_MIN_WIDTH
    const shareList = new Set<ColumnId>(['name', 'ext'])
    expect(fit(extFits, { wanted: shareList })).toEqual(sorted('name', 'ext'))
    expect(fit(extFits - 1, { wanted: shareList })).toEqual(['name'])
  })
})
