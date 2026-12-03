import { describe, it, expect } from 'vitest'
import { compareVersions } from './versions.js'

describe('compareVersions', () => {
  it('orders by number, never by string', () => {
    expect(['0.9.0', '0.61.0', '0.10.2', '0.61.1'].sort(compareVersions)).toEqual([
      '0.9.0',
      '0.10.2',
      '0.61.0',
      '0.61.1',
    ])
  })

  it('puts a pre-release below its release and orders pre-releases by number', () => {
    expect(['0.62.0', '0.62.0-beta.10', '0.61.9', '0.62.0-beta.2'].sort(compareVersions)).toEqual([
      '0.61.9',
      '0.62.0-beta.2',
      '0.62.0-beta.10',
      '0.62.0',
    ])
  })

  it('sorts a version with a non-numeric part below every numeric one, never as NaN', () => {
    expect(Number.isNaN(compareVersions('dev', '1.0.0'))).toBe(false)
    expect(['0.10.0', 'dev', '0.9.0', '(unknown)'].sort(compareVersions)).toEqual([
      '(unknown)',
      'dev',
      '0.9.0',
      '0.10.0',
    ])
  })

  it('sorts newest first when flipped, with non-numeric versions last', () => {
    expect(['0.9.0', 'dev', '0.10.0', '0.10.0-rc.1'].sort((a, b) => compareVersions(b, a))).toEqual([
      '0.10.0',
      '0.10.0-rc.1',
      '0.9.0',
      'dev',
    ])
  })

  it('is a total order: equal only for the same string', () => {
    expect(compareVersions('1.0.0', '1.0.0')).toBe(0)
    expect(compareVersions('1.0.01', '1.0.1')).not.toBe(0)
    expect(Math.sign(compareVersions('1.0.01', '1.0.1'))).toBe(-Math.sign(compareVersions('1.0.1', '1.0.01')))
  })
})
