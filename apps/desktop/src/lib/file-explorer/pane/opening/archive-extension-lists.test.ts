import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { describe, expect, it } from 'vitest'
import {
  defaultExtensions,
  diffExtensions,
  extensionsOf,
  formatExtensions,
  formatParsed,
  isValidExtension,
  mergeExtensions,
  NO_DELTAS,
  parseExtensions,
  toOverrides,
  validateRows,
  type ParsedItem,
} from './archive-extension-lists'
import { SUPPORTED_ARCHIVE_SUFFIXES } from '../volume/archive-paths'

const ok = (extension: string): ParsedItem => ({ kind: 'extension', extension })

/** The three rows parsed from their texts, for `validateRows`. */
function rows(zip: string, ooxml = '.docx', bundle = '.app') {
  return { zip: parseExtensions(zip), ooxml: parseExtensions(ooxml), bundle: parseExtensions(bundle) }
}

describe('defaultExtensions', () => {
  it('splits the built-in archive table between the archives and documents rows, each suffix once', () => {
    const named = [...defaultExtensions('zip'), ...defaultExtensions('ooxml')]
    expect(new Set(named).size).toBe(named.length)
    expect(named.map((extension) => `.${extension}`).sort()).toEqual([...SUPPORTED_ARCHIVE_SUFFIXES].sort())
  })

  it('names the best-known archives first, and the documents and bundles rows their own', () => {
    expect(defaultExtensions('zip').slice(0, 5)).toEqual(['zip', '7z', 'rar', 'tar', 'tar.gz'])
    expect(defaultExtensions('ooxml')).toContain('cbz')
    expect(defaultExtensions('bundle')).toEqual(['app', 'bundle', 'framework'])
  })
})

describe('isValidExtension', () => {
  it('takes inner dots, digits, and punctuation a name can end in', () => {
    for (const extension of ['zip', 'tar.gz', '7z', 'mod-pack', 'a_b', 'ktmod']) {
      expect(isValidExtension(extension), extension).toBe(true)
    }
  })

  it('refuses what no file name ending can be', () => {
    for (const extension of ['', '.zip', 'zip.', 'tar..gz', 'a/b', 'a\\b', 'a b', 'a\tb', 'a\u0007b']) {
      expect(isValidExtension(extension), JSON.stringify(extension)).toBe(false)
    }
  })
})

describe('mergeExtensions', () => {
  it('is the defaults for an empty delta', () => {
    expect(mergeExtensions('ooxml', [])).toEqual(defaultExtensions('ooxml'))
  })

  it('drops removed built-ins and adds added ones alphabetically after the rest', () => {
    const merged = mergeExtensions('ooxml', ['-cbr', '+war', '+ktmod'])
    expect(merged).not.toContain('cbr')
    expect(merged.slice(-2)).toEqual(['ktmod', 'war'])
    expect(merged.slice(0, 3)).toEqual(['docx', 'xlsx', 'pptx'])
  })

  it('skips what a hand edit broke, and a reserved addition', () => {
    expect(mergeExtensions('bundle', ['app', '+a b', '+exe', '?x', '-nope'])).toEqual(defaultExtensions('bundle'))
  })

  it('takes another row’s built-in as an addition (moving it between rows)', () => {
    expect(mergeExtensions('zip', ['+cbz'])).toContain('cbz')
  })
})

describe('diffExtensions', () => {
  it('is empty for the defaults, in any order', () => {
    expect(diffExtensions('bundle', ['framework', 'app', 'bundle'])).toEqual([])
  })

  it('names each removed built-in and each addition', () => {
    expect(diffExtensions('bundle', ['app', 'plugin', 'bundle'])).toEqual(['-framework', '+plugin'])
  })

  it('round-trips through mergeExtensions', () => {
    const list = ['docx', 'ktmod', 'war', 'epub']
    expect([...mergeExtensions('ooxml', diffExtensions('ooxml', list))].sort()).toEqual([...list].sort())
  })
})

describe('formatExtensions', () => {
  it('shows a list alphabetically, each with its dot', () => {
    expect(formatExtensions(['framework', 'app', 'bundle'])).toBe('.app, .bundle, .framework')
  })
})

describe('parseExtensions (the quiet fixes)', () => {
  it('adds a missing dot, lowercases, and trims stray spaces', () => {
    expect(parseExtensions('  KTMOD ,  .War')).toEqual([ok('ktmod'), ok('war')])
  })

  it('drops empty items and a repeat within the row', () => {
    expect(parseExtensions('zip,,, .zip , ZIP,rar,')).toEqual([ok('zip'), ok('rar')])
  })

  it('splits on line breaks too', () => {
    expect(parseExtensions('zip\nrar\r\n7z')).toEqual([ok('zip'), ok('rar'), ok('7z')])
  })

  it('takes off every leading dot and keeps inner ones', () => {
    expect(parseExtensions('..tar.gz')).toEqual([ok('tar.gz')])
  })

  it('keeps what it can’t fix as typed, for the problem line', () => {
    expect(parseExtensions('.tar gz, a/b, .')).toEqual([
      { kind: 'invalid', text: '.tar gz' },
      { kind: 'invalid', text: 'a/b' },
      { kind: 'onlyDots', text: '.' },
    ])
  })
})

describe('formatParsed', () => {
  it('writes the fixed list back alphabetically, keeping an unfixable item where it sorts', () => {
    expect(formatParsed(parseExtensions('War, ktmod,, .tar gz, zip'))).toBe('.ktmod, .tar gz, .war, .zip')
  })

  it('reads back to the same items', () => {
    const text = formatParsed(parseExtensions('rar, ZIP, .7z'))
    expect(text).toBe('.7z, .rar, .zip')
    expect(extensionsOf(parseExtensions(text))).toEqual(['7z', 'rar', 'zip'])
  })
})

describe('validateRows', () => {
  it('passes three lists with nothing in common', () => {
    expect(validateRows(rows('.zip, .ktmod'))).toEqual({ zip: null, ooxml: null, bundle: null })
  })

  it('reports an extension in two rows on BOTH rows, each naming the other', () => {
    const problems = validateRows(rows('.zip, .cbz', '.docx, .cbz'))
    expect(problems.zip).toEqual({ kind: 'duplicate', extension: 'cbz', otherRow: 'ooxml' })
    expect(problems.ooxml).toEqual({ kind: 'duplicate', extension: 'cbz', otherRow: 'zip' })
    expect(problems.bundle).toBeNull()
  })

  it('counts the bundle row too', () => {
    const problems = validateRows(rows('.zip, .app'))
    expect(problems.zip).toMatchObject({ kind: 'duplicate', otherRow: 'bundle' })
    expect(problems.bundle).toMatchObject({ kind: 'duplicate', otherRow: 'zip' })
  })

  it('refuses .exe, which has its own probe', () => {
    expect(validateRows(rows('.zip, .EXE')).zip).toEqual({ kind: 'reserved', extension: 'exe' })
  })

  it('reports an item it couldn’t fix, and a lone dot', () => {
    expect(validateRows(rows('.zip, a b')).zip).toEqual({ kind: 'invalid', text: 'a b' })
    expect(validateRows(rows('.zip, .')).zip).toEqual({ kind: 'onlyDots' })
  })

  it('names a row’s own item before a clash with another row', () => {
    expect(validateRows(rows('.cbz, a b', '.cbz')).zip).toEqual({ kind: 'invalid', text: 'a b' })
  })

  it('lets a row be empty', () => {
    expect(validateRows(rows('', '', '')).zip).toBeNull()
  })
})

describe('toOverrides', () => {
  const none = { addedArchives: [], addedDocuments: [], removed: [] }

  it('is empty with no edits', () => {
    expect(toOverrides(NO_DELTAS)).toEqual(none)
  })

  it('collects additions outside the built-in table by row: a Documents addition is a document', () => {
    expect(toOverrides({ zip: ['+war'], ooxml: ['+ktmod'], bundle: [] })).toEqual({
      addedArchives: ['war'],
      addedDocuments: ['ktmod'],
      removed: [],
    })
  })

  it('makes an extension in both rows a document, the kind with the guards', () => {
    expect(toOverrides({ zip: ['+odt', '+war'], ooxml: ['+odt'], bundle: [] })).toEqual({
      addedArchives: ['war'],
      addedDocuments: ['odt'],
      removed: [],
    })
  })

  it('removes a built-in taken out of its own row', () => {
    expect(toOverrides({ zip: [], ooxml: ['-cbr'], bundle: [] })).toEqual({ ...none, removed: ['cbr'] })
  })

  it('treats a built-in moved between archive rows as neither added nor removed', () => {
    expect(toOverrides({ zip: ['+cbz'], ooxml: ['-cbz'], bundle: [] })).toEqual(none)
  })

  it('adds nothing from the bundle row, and removes a built-in moved there: a bundle is no archive', () => {
    expect(toOverrides({ zip: [], ooxml: ['-cbz'], bundle: ['+cbz', '+plugin'] })).toEqual({
      ...none,
      removed: ['cbz'],
    })
  })

  it('ignores a `-x` for an extension the row doesn’t have by default, and broken entries', () => {
    expect(toOverrides({ zip: ['-docx', 'war', '+exe', '+a b'], ooxml: [], bundle: [] })).toEqual(none)
  })
})

/**
 * The cases both folds read: the Rust loader seed's test reads the same file, so the startup seed
 * and the live push fold every hand-edited `settings.json` the same way.
 */
describe('toOverrides ↔ the Rust loader seed’s fold', () => {
  type FoldCase = {
    name: string
    zip: string[]
    ooxml: string[]
    bundle: string[]
    addedArchives: string[]
    addedDocuments: string[]
    removed: string[]
  }
  const file = readFileSync(resolve(process.cwd(), 'src-tauri/src/settings/archive_extension_fold_cases.json'), 'utf8')
  const cases = (JSON.parse(file) as { cases: FoldCase[] }).cases

  it('reads the shared cases', () => {
    expect(cases.length).toBeGreaterThan(5)
  })

  it.each(cases)('$name', ({ zip, ooxml, bundle, addedArchives, addedDocuments, removed }) => {
    expect(toOverrides({ zip, ooxml, bundle })).toEqual({ addedArchives, addedDocuments, removed })
  })

  it('knows the same Documents row defaults as the Rust fold', () => {
    const rust = readFileSync(resolve(process.cwd(), 'src-tauri/src/settings/archive_extensions.rs'), 'utf8')
    const start = rust.indexOf('const OOXML_ROW_DEFAULTS')
    const table = rust.slice(start, rust.indexOf('];', start))
    const rustDefaults = [...table.matchAll(/"([^"]+)"/g)].map((m) => m[1])
    expect([...rustDefaults].sort()).toEqual([...defaultExtensions('ooxml')].sort())
  })
})
