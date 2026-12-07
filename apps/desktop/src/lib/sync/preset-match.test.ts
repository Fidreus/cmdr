import { describe, expect, it } from 'vitest'
import type { CompareOptions, SyncPreset } from '#lib/tauri-commands/sync.js'
import { presetMatches } from './preset-match'

describe('presetMatches', () => {
  const DEFAULTS: Required<CompareOptions> = {
    by: 'dateAndSize',
    toleranceSecs: 2,
    ignoreHourShift: false,
    timeOffsetSecs: 0,
    subfolders: true,
    includeHidden: false,
    filter: { include: [], exclude: [] },
  }
  const here: SyncPreset = {
    id: 'here',
    name: 'Here',
    left: { volumeId: 'root', path: '/a' },
    right: { volumeId: 'root', path: '/b' },
    mode: 'mirrorRight',
    options: {
      by: 'dateAndSize',
      toleranceSecs: 2,
      ignoreHourShift: false,
      timeOffsetSecs: 0,
      subfolders: true,
      includeHidden: false,
      filter: { include: ['*.jpg'], exclude: [] },
    },
  }

  it('matches the same folders, mode, and options, whatever the id, name, or key order', () => {
    const saved: SyncPreset = {
      ...here,
      id: 'p1',
      name: 'Photos',
      options: {
        filter: { exclude: [], include: ['*.jpg'] },
        includeHidden: false,
        subfolders: true,
        timeOffsetSecs: 0,
        ignoreHourShift: false,
        toleranceSecs: 2,
        by: 'dateAndSize',
      },
    }
    expect(presetMatches(saved, here, DEFAULTS)).toBe(true)
  })

  it('tells a changed folder, mode, option, or filter apart', () => {
    expect(presetMatches({ ...here, right: { volumeId: 'root', path: '/c' } }, here, DEFAULTS)).toBe(false)
    expect(presetMatches({ ...here, left: null }, here, DEFAULTS)).toBe(false)
    expect(presetMatches({ ...here, mode: 'bothWays' }, here, DEFAULTS)).toBe(false)
    expect(presetMatches({ ...here, options: { ...here.options, subfolders: false } }, here, DEFAULTS)).toBe(false)
    expect(
      presetMatches(
        { ...here, options: { ...here.options, filter: { include: ['*.png'], exclude: [] } } },
        here,
        DEFAULTS,
      ),
    ).toBe(false)
  })

  it('reads a missing option as its default', () => {
    expect(presetMatches({ ...here, options: { filter: { include: ['*.jpg'] } } }, here, DEFAULTS)).toBe(true)
  })
})
