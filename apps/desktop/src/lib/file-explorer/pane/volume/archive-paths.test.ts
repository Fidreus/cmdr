/**
 * Tests for the archive-path vocabulary: the suffix tables and the two boundary
 * checks (`pathCrossesArchiveBoundary` / `pathInsideArchive`), plus the two name
 * helpers built on them. All pure string checks, no mocks needed.
 */

import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { afterEach, describe, it, expect } from 'vitest'
import {
  pathCrossesArchiveBoundary,
  pathInsideArchive,
  isWritableArchiveName,
  archiveNameFromPath,
  hasSupportedArchiveExtension,
  isArchiveContinuationName,
  SUPPORTED_ARCHIVE_SUFFIXES,
  WRITABLE_ARCHIVE_SUFFIXES,
  mayHoldSfxArchive,
  unconfirmedSfxArchiveOf,
  archiveRootOf,
  isInsideSignedPackage,
  isUserAddedArchiveName,
} from './archive-paths'
import { rememberSfxArchive, resetSfxArchivesForTests } from './confirmed-sfx-archives.svelte'
import {
  resetArchiveExtensionOverridesForTests,
  setArchiveExtensionOverrides,
} from './archive-extension-overrides.svelte'

describe('pathCrossesArchiveBoundary — the WIDE, navigate-into check', () => {
  it('is true at the archive root and anywhere inside it', () => {
    expect(pathCrossesArchiveBoundary('/a/foo.zip')).toBe(true) // the archive root itself
    expect(pathCrossesArchiveBoundary('/a/foo.zip/inner')).toBe(true)
    expect(pathCrossesArchiveBoundary('/a/foo.zip/inner/deep/file.txt')).toBe(true)
  })

  it('is false for a plain folder that merely CONTAINS an archive', () => {
    // The pane is at `/a`, listing `foo.zip` as a row — not inside it.
    expect(pathCrossesArchiveBoundary('/a')).toBe(false)
    expect(pathCrossesArchiveBoundary('/a/b/c')).toBe(false)
  })

  it('matches the case-insensitive extension, and any component (nested leftmost)', () => {
    expect(pathCrossesArchiveBoundary('/a/foo.ZIP/inner')).toBe(true)
    expect(pathCrossesArchiveBoundary('/a/archive.name.zip')).toBe(true)
    // Leftmost archive component makes the whole path cross; the inner b.zip
    // is a plain entry the FE can't distinguish, but the answer (true) is right.
    expect(pathCrossesArchiveBoundary('/a.zip/b.zip/x')).toBe(true)
  })

  it('is NOT decidable-true for a component whose extension is not an archive', () => {
    // `foo.zip.txt`: final extension is txt, so the STRING doesn't cross a boundary.
    expect(pathCrossesArchiveBoundary('/a/foo.zip.txt')).toBe(false)
    // A leading-dot dotfile has no stem, so `.zip` is not an extension.
    expect(pathCrossesArchiveBoundary('/a/.zip')).toBe(false)
    // No dot at all.
    expect(pathCrossesArchiveBoundary('/a/zip/file')).toBe(false)
  })

  it('a real directory literally named foo.zip is NOT decidable here (backend corrects)', () => {
    // Extension-only: the FE reads this as inside-an-archive. The backend
    // stat+magic check corrects a real directory to plain navigation; the FE only
    // uses this for read-only gating, where the false positive is safe.
    expect(pathCrossesArchiveBoundary('/a/foo.zip/anything')).toBe(true)
  })
})

/**
 * The narrow half of the split, and the reason the split exists: a site that
 * operates ON a path (preview it, move it, rename it) must treat the `.zip` file
 * ITSELF as an ordinary file, exactly as the backend's `path_is_inside_archive`
 * does. Only a path with a non-empty INNER part is unreachable through `std::fs`.
 */
describe('pathInsideArchive — the NARROW, operate-on check', () => {
  it('is false for the archive file itself, true only for something inside it', () => {
    // The distinction the whole split turns on.
    expect(pathInsideArchive('/a/foo.zip')).toBe(false)
    expect(pathInsideArchive('/a/foo.zip/inner')).toBe(true)
    expect(pathInsideArchive('/a/foo.zip/inner/deep/file.txt')).toBe(true)
  })

  it('is false for ordinary paths, archive-free or not', () => {
    expect(pathInsideArchive('/a')).toBe(false)
    expect(pathInsideArchive('/a/b/c')).toBe(false)
    expect(pathInsideArchive('/a/notes.txt')).toBe(false)
  })

  it('reads a trailing slash as still being AT the archive root', () => {
    // `/a/foo.zip/` names the archive, not an entry in it: the inner path is empty.
    // Splitting on '/' leaves a trailing empty segment, which must not read as one.
    expect(pathInsideArchive('/a/foo.zip/')).toBe(false)
  })

  it('uses the leftmost boundary, matching the wide check and the backend', () => {
    // The outer `.zip` is the boundary, so `b.zip` is an entry inside it.
    expect(pathInsideArchive('/a.zip/b.zip')).toBe(true)
    expect(pathInsideArchive('/a/foo.ZIP/inner')).toBe(true)
  })

  it('agrees with the wide check everywhere except at the archive root', () => {
    // Pins the exact shape of the difference, so neither can drift into the other.
    for (const path of ['/a', '/a/b/c', '/a/foo.zip/inner', '/a/foo.zip.txt']) {
      expect(pathInsideArchive(path), path).toBe(pathCrossesArchiveBoundary(path))
    }
    expect(pathCrossesArchiveBoundary('/a/foo.zip')).toBe(true)
    expect(pathInsideArchive('/a/foo.zip')).toBe(false)
  })
})

/**
 * The two suffix tables are one decision written twice, in two languages, and
 * nothing but this test makes them agree. Drift is silent and asymmetric: a
 * suffix the backend browses but the FE doesn't know is a pane whose write
 * affordances stay ON inside a read-only container, which is the direction that
 * costs a user their data.
 *
 * Reading the Rust source is the same trick `archive-enter-policy.test.ts` uses
 * to pin a claim about a file it can't import.
 */
describe('archive suffix table ↔ the backend`s `format_for_name`', () => {
  it('knows exactly the suffixes the Rust table does', () => {
    const rust = readFileSync(resolve(process.cwd(), '../../crates/cmdr-fs/src/archive_format.rs'), 'utf8')
    // The `SUFFIXES` const's entries: `(".tar.gz", ArchiveFormat::…)`.
    const table = rust.slice(rust.indexOf('const SUFFIXES'), rust.indexOf('];', rust.indexOf('const SUFFIXES')))
    const backendSuffixes = [...table.matchAll(/\("(\.[^"]+)"/g)].map((m) => m[1])
    expect(backendSuffixes.length, 'failed to parse the Rust SUFFIXES table').toBeGreaterThan(10)

    for (const suffix of backendSuffixes) {
      expect(SUPPORTED_ARCHIVE_SUFFIXES, `backend browses ${suffix}, the FE does not`).toContain(suffix)
    }
    expect([...SUPPORTED_ARCHIVE_SUFFIXES].sort()).toEqual([...backendSuffixes].sort())
  })

  it('treats every document container as browsable AND writable, like the zip it is', () => {
    // #1736: Cmdr edits what it can technically edit, documents included.
    const documents = ['.docx', '.xlsx', '.pptx', '.jar', '.apk', '.epub', '.ipa', '.xpi', '.vsix', '.whl']
    for (const suffix of documents) {
      expect(SUPPORTED_ARCHIVE_SUFFIXES, suffix).toContain(suffix)
      expect(isWritableArchiveName(`report${suffix.toUpperCase()}`), suffix).toBe(true)
    }
    expect(WRITABLE_ARCHIVE_SUFFIXES).toEqual(['.zip', '.cbz', ...documents])
  })

  it('makes exactly the zips writable, mirroring the backend write guard', () => {
    // The backend admits `ArchiveFormat::Zip` and `Ooxml` (`ensure_zip_writable`).
    // Every suffix its table maps to one of those is writable here, and no other.
    const table = readFileSync(resolve(process.cwd(), '../../crates/cmdr-fs/src/archive_format.rs'), 'utf8')
    const zipSuffixes = [...table.matchAll(/\("(\.[^"]+)", ArchiveFormat::(Zip|Ooxml)\)/g)].map((m) => m[1])
    expect(zipSuffixes.length, 'failed to parse the Rust SUFFIXES table').toBeGreaterThan(10)
    expect([...WRITABLE_ARCHIVE_SUFFIXES].sort()).toEqual([...zipSuffixes].sort())
  })

  it('treats RAR continuation parts exactly as the shared case list says', () => {
    const cases = readFileSync(
      resolve(process.cwd(), '../../crates/cmdr-fs/src/archive_continuation_cases.txt'),
      'utf8',
    )
      .split('\n')
      .filter((line) => line.length > 0 && !line.startsWith('#'))
      .map((line) => line.split('\t'))
    expect(cases.length, 'failed to parse the shared case list').toBeGreaterThan(10)
    for (const [verdict, name] of cases) {
      expect(['browsable', 'continuation', 'plain'], `verdict in ${name}`).toContain(verdict)
      expect(hasSupportedArchiveExtension(name), name).toBe(verdict === 'browsable')
      expect(isArchiveContinuationName(name), name).toBe(verdict === 'continuation')
    }
    // A later part is an ordinary file everywhere a name decides archive-ness.
    expect(pathCrossesArchiveBoundary('/a/backup.part2.rar')).toBe(false)
    expect(pathCrossesArchiveBoundary('/a/backup.part1.rar')).toBe(true)
  })
})

describe('pathInsideArchive — tar family and 7z', () => {
  it('recognizes the compressed-tar suffixes and 7z', () => {
    for (const name of [
      'a.tar',
      'a.tar.gz',
      'a.tgz',
      'a.tar.xz',
      'a.txz',
      'a.tar.bz2',
      'a.tbz2',
      'a.tar.zst',
      'a.tar.lz4',
      'a.tlz4',
      'a.tar.br',
      'a.tbr',
      'a.tar.Z',
      'a.tZ',
      'a.TAZ',
      'a.7z',
    ]) {
      expect(pathInsideArchive(`/dir/${name}/inner`), name).toBe(true)
    }
  })

  it('treats a single compressed file as a folder holding the one file', () => {
    // The `.gz` itself is an ordinary file; only a path past it is inside.
    expect(pathInsideArchive('/dir/notes.txt.gz')).toBe(false)
    for (const name of ['notes.txt.gz', 'data.zst', 'a.bz2', 'a.xz', 'a.lz4', 'a.br', 'a.Z']) {
      expect(pathInsideArchive(`/dir/${name}/inner`), name).toBe(true)
      expect(isWritableArchiveName(name), name).toBe(false)
    }
  })

  it('reads an LZH as a read-only archive under either suffix', () => {
    for (const name of ['old.lzh', 'old.lha', 'GAME.LHA']) {
      expect(pathInsideArchive(`/dir/${name}/inner`), name).toBe(true)
      expect(isWritableArchiveName(name), name).toBe(false)
    }
  })

  it('reads a cabinet as a read-only archive', () => {
    for (const name of ['setup.cab', 'DRIVER.CAB']) {
      expect(pathInsideArchive(`/dir/${name}/inner`), name).toBe(true)
      expect(isWritableArchiveName(name), name).toBe(false)
    }
  })
})

describe('archiveNameFromPath — the archive display name for a prompt', () => {
  it('returns the archive segment for the archive root and any inner path', () => {
    expect(archiveNameFromPath('/a/photos.zip')).toBe('photos.zip')
    expect(archiveNameFromPath('/a/photos.zip/inner/x.jpg')).toBe('photos.zip')
  })

  it('picks the LEFTMOST archive segment (outer archive governs)', () => {
    expect(archiveNameFromPath('/x/foo.tar/bar.zip/y')).toBe('foo.tar')
  })

  it('falls back to the basename when no segment is an archive', () => {
    expect(archiveNameFromPath('/a/b/c.txt')).toBe('c.txt')
  })
})

describe('a self-extracting `.exe` (sniff-confirmed, never a plain archive name)', () => {
  afterEach(() => {
    resetSfxArchivesForTests()
  })

  it('names `.exe` as worth a probe, with a stem, in any case', () => {
    expect(mayHoldSfxArchive('setup.exe')).toBe(true)
    expect(mayHoldSfxArchive('SETUP.EXE')).toBe(true)
    expect(mayHoldSfxArchive('.exe')).toBe(false)
    expect(mayHoldSfxArchive('setup.zip')).toBe(false)
  })

  it('is never an archive by name: a listing row stays a plain file', () => {
    expect(hasSupportedArchiveExtension('setup.exe')).toBe(false)
    expect(SUPPORTED_ARCHIVE_SUFFIXES).not.toContain('.exe')
    expect(pathCrossesArchiveBoundary('/a/setup.exe')).toBe(false)
    expect(pathInsideArchive('/a/setup.exe/inner')).toBe(false)
  })

  it('names the unconfirmed `.exe` a listing would enter, and nothing once confirmed', () => {
    expect(unconfirmedSfxArchiveOf('/a/setup.exe')).toBe('/a/setup.exe')
    expect(unconfirmedSfxArchiveOf('/a/setup.exe/docs/readme.txt')).toBe('/a/setup.exe')
    // Leftmost wins: the first `.exe` is the archive, a second one is its entry.
    expect(unconfirmedSfxArchiveOf('/a/setup.exe/inner.exe/x')).toBe('/a/setup.exe')
    // An `.exe` inside a zip is the zip's entry, never a probe on the drive.
    expect(unconfirmedSfxArchiveOf('/a/b.zip/setup.exe/x')).toBeNull()
    expect(unconfirmedSfxArchiveOf('/a/docs')).toBeNull()
    expect(unconfirmedSfxArchiveOf('/a/.exe/x')).toBeNull()
    rememberSfxArchive('/a/setup.exe')
    expect(unconfirmedSfxArchiveOf('/a/setup.exe/docs')).toBeNull()
  })

  it('crosses the boundary once the backend confirmed it, and only that one', () => {
    rememberSfxArchive('/a/setup.exe')
    expect(pathCrossesArchiveBoundary('/a/setup.exe')).toBe(true)
    expect(pathCrossesArchiveBoundary('/a/setup.exe/docs')).toBe(true)
    expect(pathInsideArchive('/a/setup.exe')).toBe(false)
    expect(pathInsideArchive('/a/setup.exe/docs/readme.txt')).toBe(true)
    expect(archiveRootOf('/a/setup.exe/docs')).toBe('/a/setup.exe')
    expect(archiveNameFromPath('/a/setup.exe/docs')).toBe('setup.exe')
    expect(pathCrossesArchiveBoundary('/a/other.exe')).toBe(false)
  })
})

/**
 * The person's edits to the suffix table (Settings › Opening files) reach every boundary check:
 * an added extension crosses like a built-in, and a removed one is a plain name again.
 */
describe('the suffix table with the person’s added and removed extensions', () => {
  afterEach(resetArchiveExtensionOverridesForTests)

  it('makes an added extension an archive boundary, case-insensitively', () => {
    expect(hasSupportedArchiveExtension('pack.ktmod')).toBe(false)
    setArchiveExtensionOverrides({ addedArchives: ['ktmod'], addedDocuments: [], removed: [] })
    expect(hasSupportedArchiveExtension('pack.KTMOD')).toBe(true)
    expect(pathCrossesArchiveBoundary('/a/pack.ktmod')).toBe(true)
    expect(pathInsideArchive('/a/pack.ktmod/inner')).toBe(true)
    expect(archiveRootOf('/a/pack.ktmod/inner/x.txt')).toBe('/a/pack.ktmod')
  })

  it('makes a removed built-in a plain name, leaving the rest alone', () => {
    setArchiveExtensionOverrides({ addedArchives: [], addedDocuments: [], removed: ['cbr'] })
    expect(hasSupportedArchiveExtension('issue.cbr')).toBe(false)
    expect(pathCrossesArchiveBoundary('/a/issue.cbr/page.jpg')).toBe(false)
    expect(hasSupportedArchiveExtension('issue.cbz')).toBe(true)
  })

  it('lets the longest suffix decide, so a removed compound makes a plain file, as the backend does', () => {
    setArchiveExtensionOverrides({ addedArchives: [], addedDocuments: [], removed: ['tar.gz'] })
    // `x.tar.gz` ends in `.gz` too, but its longest suffix is the removed one: a plain file, never a `.gz`.
    expect(hasSupportedArchiveExtension('x.tar.gz')).toBe(false)
    expect(hasSupportedArchiveExtension('x.gz')).toBe(true)
    expect(hasSupportedArchiveExtension('x.tgz')).toBe(true)
    // The other way round: removing `.gz` leaves `.tar.gz` a tar.
    setArchiveExtensionOverrides({ addedArchives: [], addedDocuments: [], removed: ['gz'] })
    expect(hasSupportedArchiveExtension('x.tar.gz')).toBe(true)
    expect(hasSupportedArchiveExtension('x.gz')).toBe(false)
  })

  it('lets a longer added suffix win over the built-in it ends in, and a shorter one lose', () => {
    setArchiveExtensionOverrides({ addedArchives: ['backup.zip'], addedDocuments: [], removed: ['zip'] })
    expect(isUserAddedArchiveName('a.backup.zip')).toBe(true)
    expect(hasSupportedArchiveExtension('a.backup.zip')).toBe(true)
    expect(hasSupportedArchiveExtension('a.zip')).toBe(false)
  })

  it('tells an added name from a built-in one, for the write gate', () => {
    setArchiveExtensionOverrides({ addedArchives: ['ktmod'], addedDocuments: [], removed: [] })
    expect(isUserAddedArchiveName('pack.ktmod')).toBe(true)
    expect(isUserAddedArchiveName('pack.zip')).toBe(false)
    expect(isUserAddedArchiveName('.ktmod')).toBe(false)
  })

  it('leaves the built-in table itself alone, so the backend parity test compares built-ins only', () => {
    setArchiveExtensionOverrides({ addedArchives: ['ktmod'], addedDocuments: [], removed: ['zip'] })
    expect(SUPPORTED_ARCHIVE_SUFFIXES).toContain('.zip')
    expect(SUPPORTED_ARCHIVE_SUFFIXES).not.toContain('.ktmod')
  })
})

describe('isInsideSignedPackage', () => {
  it('names a path at or inside a signed app or code package, by its archive root', () => {
    expect(isInsideSignedPackage('/a/app.jar')).toBe(true)
    expect(isInsideSignedPackage('/a/App.APK/res/icon.png')).toBe(true)
    expect(isInsideSignedPackage('/a/tool-1.0-py3-none-any.whl/tool/__init__.py')).toBe(true)
  })

  it('leaves plain archives, documents, and paths outside any archive alone', () => {
    expect(isInsideSignedPackage('/a/photos.zip/x.jpg')).toBe(false)
    expect(isInsideSignedPackage('/a/report.docx/word')).toBe(false)
    expect(isInsideSignedPackage('/a/jar/notes.txt')).toBe(false)
  })
})
