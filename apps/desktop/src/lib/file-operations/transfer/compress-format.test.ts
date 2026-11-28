import { describe, it, expect } from 'vitest'
import {
  compressFormatFromLeaf,
  compressFormatFromPath,
  isValidArchiveLeaf,
  withArchiveExtension,
} from './compress-format'

describe('compressFormatFromLeaf', () => {
  it('reads the suffix, case-insensitively', () => {
    expect(compressFormatFromLeaf('a.zip')).toBe('zip')
    expect(compressFormatFromLeaf('a.7z')).toBe('7z')
    expect(compressFormatFromLeaf('A.ZIP')).toBe('zip')
    expect(compressFormatFromLeaf('A.7Z')).toBe('7z')
  })

  it('answers null for any other leaf', () => {
    expect(compressFormatFromLeaf('a.tar')).toBeNull()
    expect(compressFormatFromLeaf('a.7')).toBeNull()
    expect(compressFormatFromLeaf('a7z')).toBeNull()
    expect(compressFormatFromLeaf('')).toBeNull()
  })

  it('counts a bare suffix', () => {
    expect(compressFormatFromLeaf('.7z')).toBe('7z')
  })
})

describe('compressFormatFromPath', () => {
  it('reads the last segment only', () => {
    expect(compressFormatFromPath('/a.zip/b.7z')).toBe('7z')
    expect(compressFormatFromPath('/a.7z/b')).toBeNull()
    expect(compressFormatFromPath('/a/b.7z/')).toBeNull()
    expect(compressFormatFromPath('b.zip')).toBe('zip')
  })
})

describe('isValidArchiveLeaf', () => {
  it('accepts a name with either suffix', () => {
    expect(isValidArchiveLeaf('a.zip')).toBe(true)
    expect(isValidArchiveLeaf('a.7Z')).toBe(true)
    expect(isValidArchiveLeaf('x.y.7z')).toBe(true)
  })

  it('rejects a bare suffix or another ending', () => {
    expect(isValidArchiveLeaf('.zip')).toBe(false)
    expect(isValidArchiveLeaf('.7z')).toBe(false)
    expect(isValidArchiveLeaf('a.tar')).toBe(false)
    expect(isValidArchiveLeaf('')).toBe(false)
  })
})

describe('withArchiveExtension', () => {
  it('swaps a trailing suffix and nothing else', () => {
    expect(withArchiveExtension('/d/photos.zip', '7z')).toBe('/d/photos.7z')
    expect(withArchiveExtension('/d/photos.7z', 'zip')).toBe('/d/photos.zip')
    expect(withArchiveExtension('/d/my.photos.zip', '7z')).toBe('/d/my.photos.7z')
    expect(withArchiveExtension('/d.zip/photos.zip', '7z')).toBe('/d.zip/photos.7z')
  })

  it('matches case-insensitively', () => {
    expect(withArchiveExtension('/d/Photos.ZIP', '7z')).toBe('/d/Photos.7z')
  })

  it('appends when the leaf has neither suffix', () => {
    expect(withArchiveExtension('/d/photos', '7z')).toBe('/d/photos.7z')
    expect(withArchiveExtension('/d/photos.tar', 'zip')).toBe('/d/photos.tar.zip')
  })

  it('leaves a path with no leaf alone', () => {
    expect(withArchiveExtension('', '7z')).toBe('')
    expect(withArchiveExtension('/d/', '7z')).toBe('/d/')
  })

  it('swaps a bare suffix', () => {
    expect(withArchiveExtension('/d/.zip', '7z')).toBe('/d/.7z')
  })
})
