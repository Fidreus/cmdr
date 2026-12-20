/**
 * The Full-view column registry: the persisted visibility set (old files, bad files,
 * newer files, all off) and what each column's header sorts by.
 */
import { describe, it, expect } from 'vitest'
import {
  COLUMN_ORDER,
  DEFAULT_VISIBLE,
  FIT_DROP_ORDER,
  parseVisibleColumns,
  serializeVisibleColumns,
  sortColumnOf,
  TOGGLEABLE_COLUMNS,
  withColumnVisible,
} from './full-list-column-model'

describe('parseVisibleColumns', () => {
  it('reads a tab saved before the field as Size and Date', () => {
    expect([...parseVisibleColumns(undefined)].sort()).toEqual(['date', 'size'])
  })

  it('reads anything malformed as the default, never sharing the default set', () => {
    for (const raw of [null, 'size', 42, { size: true }]) {
      const parsed = parseVisibleColumns(raw)
      expect([...parsed].sort()).toEqual(['date', 'size'])
      expect(parsed).not.toBe(DEFAULT_VISIBLE)
    }
  })

  it('drops unknown ids, like a column from a newer build or Ext and Git', () => {
    expect([...parseVisibleColumns(['tags', 'future', 'ext', 'git', 7, 'attributes'])]).toEqual(['tags', 'attributes'])
  })

  it('keeps an empty array as all off', () => {
    expect(parseVisibleColumns([]).size).toBe(0)
  })
})

describe('serializeVisibleColumns', () => {
  it('writes menu order whatever the insertion order, so the JSON stays stable', () => {
    expect(serializeVisibleColumns(new Set(['attributes', 'size', 'tags']))).toEqual(['tags', 'size', 'attributes'])
  })

  it('round-trips through the parse', () => {
    const all = new Set(TOGGLEABLE_COLUMNS)
    expect(parseVisibleColumns(serializeVisibleColumns(all))).toEqual(all)
  })
})

describe('withColumnVisible', () => {
  it('returns a new set, leaving the old one alone', () => {
    const next = withColumnVisible(DEFAULT_VISIBLE, 'tags', true)
    expect([...next].sort()).toEqual(['date', 'size', 'tags'])
    expect([...DEFAULT_VISIBLE].sort()).toEqual(['date', 'size'])
    expect([...withColumnVisible(next, 'size', false)].sort()).toEqual(['date', 'tags'])
  })
})

describe('the registry', () => {
  it('orders Tags after Ext and Attributes last', () => {
    expect(COLUMN_ORDER).toEqual(['name', 'git', 'ext', 'tags', 'size', 'date', 'attributes'])
  })

  it('drops only droppable columns, never Name, Git, or Size', () => {
    expect(FIT_DROP_ORDER).toEqual(['attributes', 'tags', 'date', 'ext'])
  })

  it('maps each header to its sort, the date one to the requested date', () => {
    expect(sortColumnOf('name', null)).toBe('name')
    expect(sortColumnOf('ext', null)).toBe('extension')
    expect(sortColumnOf('size', 'name')).toBe('size')
    expect(sortColumnOf('date', 'created')).toBe('created')
    expect(sortColumnOf('date', 'name')).toBe('modified')
    expect(sortColumnOf('tags', null)).toBe('tags')
    expect(sortColumnOf('attributes', null)).toBe('attributes')
    expect(sortColumnOf('git', 'name')).toBeNull()
  })
})
