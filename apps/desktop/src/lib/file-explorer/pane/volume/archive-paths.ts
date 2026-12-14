/**
 * Archive-path vocabulary: which suffixes make a name an archive, which of those
 * are writable, and the two boundary checks (`pathCrossesArchiveBoundary` /
 * `pathInsideArchive`) every archive-aware site picks between. Pure, no I/O, no
 * store: a leaf `volume-capabilities.ts` and its consumers build on.
 */

/**
 * The supported archive-name SUFFIXES, MIRRORING the backend's `format_for_name`
 * (`crates/cmdr-fs/src/archive_format.rs`). Kept in lockstep — the FE does the
 * cheap suffix pre-filter, the backend stat- and magic-confirms on actual
 * navigation. Suffix-based (not just the last `.ext`) and longest-first, so
 * `.tar.gz` is a tar, never `.tar` nor a single compressed file named `x.tar`.
 */
export const SUPPORTED_ARCHIVE_SUFFIXES: readonly string[] = [
  '.tar.gz',
  '.tar.bz2',
  '.tar.xz',
  '.tar.zst',
  '.tar.lz4',
  '.tar.br',
  '.tar.z',
  '.tgz',
  '.tbz2',
  '.tbz',
  '.txz',
  '.tzst',
  '.tlz4',
  '.tbr',
  '.tz',
  '.taz',
  '.tar',
  '.zip',
  '.7z',
  '.lzh',
  '.lha',
  '.cab',
  '.rar',
  // Comic book archives: a renamed RAR, 7z, tar, or zip.
  '.cbr',
  '.cb7',
  '.cbt',
  '.cbz',
  // Zip containers that are a DOCUMENT or an app package rather than an archive
  // the user assembled. Browsable, never writable — see below.
  '.docx',
  '.xlsx',
  '.pptx',
  '.jar',
  '.apk',
  '.epub',
  '.ipa',
  '.xpi',
  '.vsix',
  '.whl',
  // A single compressed file: a read-only folder holding the one decompressed
  // file. After every tar alias, so `.tar.gz` stays a tar. `.z` is `.Z`, since
  // the match is case-insensitive.
  '.bz2',
  '.zst',
  '.lz4',
  '.gz',
  '.xz',
  '.br',
  '.z',
]

/**
 * The WRITABLE archive suffixes: zip, and `.cbz` (a zip its owner assembled from
 * images, which the backend routes to `ArchiveFormat::Zip`). tar, 7z, LZH, cabinets,
 * and RAR are browse + extract only, so a pane inside one gets the read-only archive
 * capability. Mirrors the backend write chokepoint (`archive_edit::ensure_zip_writable`).
 *
 * A DOCUMENT container (`.docx`, `.jar`, …) is absent for a stronger reason than
 * tar and 7z are: those simply have no mutator, while a `.docx` IS a zip and the
 * mutator would happily rewrite one. Letting a user rename or delete parts while
 * wandering inside a Word file hands them a corrupt document, so the backend
 * refuses it by TYPE (`ArchiveFormat::Ooxml` never satisfies `ensure_zip_writable`)
 * and this list keeps the UI honest about it. ❌ Never add one here.
 */
export const WRITABLE_ARCHIVE_SUFFIXES: readonly string[] = ['.zip', '.cbz']

/**
 * The SNIFF-CONFIRMED suffixes, MIRRORING the backend's `sniffed_format_for_name`
 * (`crates/cmdr-fs/src/archive_format.rs`): a name that MAY hold an archive, which only
 * its bytes can say. A self-extracting RAR is an `.exe` with the archive appended.
 * ❗ Never part of `SUPPORTED_ARCHIVE_SUFFIXES`: an `.exe` row is a plain file (`isArchive`
 * false, no Enter popup), and Enter probes it (`probeSfxArchive`) instead.
 */
export const SNIFFED_ARCHIVE_SUFFIXES: readonly string[] = ['.exe']

/** Whether `name` MAY hold a self-extracting archive (an `.exe`): worth one probe on Enter. */
export function mayHoldSfxArchive(name: string): boolean {
  return SNIFFED_ARCHIVE_SUFFIXES.some((s) => nameHasSuffix(name, s))
}

/**
 * The `.exe` files the backend's probe confirmed as self-extracting archives, by path, so the
 * pure string boundary checks below treat `/a/setup.exe` as an archive from then on. Bounded:
 * the oldest goes first. A per-session memory of what the backend said, never a guess.
 */
const CONFIRMED_SFX_CAP = 256
const confirmedSfxArchives = new Set<string>()

/** Records that the backend confirmed `path` (an `.exe`) as a self-extracting archive. */
export function rememberSfxArchive(path: string): void {
  confirmedSfxArchives.delete(path)
  confirmedSfxArchives.add(path)
  if (confirmedSfxArchives.size > CONFIRMED_SFX_CAP) {
    const oldest = confirmedSfxArchives.values().next().value
    if (oldest !== undefined) confirmedSfxArchives.delete(oldest)
  }
}

/** Forgets every confirmed self-extracting archive. For tests. */
export function resetSfxArchivesForTests(): void {
  confirmedSfxArchives.clear()
}

/**
 * The index of the first segment that is an archive boundary: one carrying a supported archive
 * extension, or an `.exe` the backend confirmed. `-1` when none. Leftmost wins, as in the backend.
 */
export function archiveBoundaryIndex(segments: readonly string[]): number {
  return segments.findIndex(
    (segment, index) =>
      hasSupportedArchiveExtension(segment) ||
      (confirmedSfxArchives.size > 0 && confirmedSfxArchives.has(segments.slice(0, index + 1).join('/'))),
  )
}

/** Whether `name` ends with `suffix` and has a real stem before it. */
function nameHasSuffix(name: string, suffix: string): boolean {
  const lower = name.toLowerCase()
  return lower.endsWith(suffix) && lower.length > suffix.length
}

/**
 * Whether `name` is `<stem>.partN.rar` with N above one (leading zeros don't
 * count): a later volume of a multi-volume RAR set, which only its first part
 * opens. Mirrors the backend's `names_a_later_rar_part`; both are held to
 * `crates/cmdr-fs/src/archive_continuation_cases.txt`.
 */
function namesALaterRarPart(name: string): boolean {
  const match = /^(.+)\.part(\d+)\.rar$/.exec(name.toLowerCase())
  if (!match) return false
  const number = match[2].replace(/^0+/, '')
  return number !== '' && number !== '1'
}

/**
 * Whether `name` is a LATER part of a multi-volume RAR set, by name alone: a
 * later `<stem>.partN.rar`, or an old-style `<stem>.r00`–`<stem>.r99`. Never an
 * archive (only the first part opens the set), and dimmed in a listing. ❌ Not
 * `.s00` and beyond: `.s19` is a firmware file. Mirrors the backend's
 * `is_archive_continuation_name`; both are held to
 * `crates/cmdr-fs/src/archive_continuation_cases.txt`.
 */
export function isArchiveContinuationName(name: string): boolean {
  return namesALaterRarPart(name) || /^.+\.r\d\d$/i.test(name)
}

/**
 * True if `name`'s suffix is a supported archive format (case-insensitive).
 * Mirrors the backend's `has_supported_archive_extension`, including its rule
 * that a later RAR part (`x.part2.rar`) is a plain file, not an archive.
 */
export function hasSupportedArchiveExtension(name: string): boolean {
  if (namesALaterRarPart(name)) return false
  return SUPPORTED_ARCHIVE_SUFFIXES.some((s) => nameHasSuffix(name, s))
}

/** True if `name` is a WRITABLE archive (zip, `.cbz`); tar, 7z, and RAR return false. */
export function isWritableArchiveName(name: string): boolean {
  return WRITABLE_ARCHIVE_SUFFIXES.some((s) => nameHasSuffix(name, s))
}

/**
 * Whether `path` is AT or inside a supported archive — the WIDE half of the pair,
 * a pure extension-only string check (NO I/O) mirroring the backend's
 * `path_crosses_archive_boundary`: ANY path component (not just the last)
 * carrying a supported archive extension crosses. `/a/foo.zip` (the archive root)
 * and `/a/foo.zip/inner` both return true; `/a` (a plain folder that merely
 * CONTAINS `foo.zip`) does not.
 *
 * This is the ENTER-IT question, so it's what a site gating on the PANE's path
 * wants: a pane sitting at `/a/foo.zip` is showing the archive's contents, and
 * a git lookup, a disk-space query, or a write-capability row must treat it as
 * such. For a site that operates ON a path — preview it, move it, rename it —
 * reach for `pathInsideArchive` instead: the `.zip` file itself is an ordinary
 * file there.
 *
 * This is a lower bound the backend corrects: a real directory literally named
 * `foo.zip`, or a mislabeled non-archive file, is NOT decidable here (it needs a
 * stat + magic sniff). The FE uses it only for read-only capability gating, where
 * a false "read-only" is safe (the backend rejects a genuinely writable-target
 * mistake) and a missed one is caught by the backend `ReadOnlyDevice` net.
 */
export function pathCrossesArchiveBoundary(path: string): boolean {
  return archiveBoundaryIndex(path.split('/')) !== -1
}

/**
 * Whether `path` points at something strictly INSIDE a supported archive — the
 * NARROW half, mirroring the backend's `path_is_inside_archive`. True only when
 * the archive boundary is followed by a non-empty inner path:
 * `/a/foo.zip/inner` yes, `/a/foo.zip` (and `/a/foo.zip/`) no.
 *
 * The distinction is load-bearing, in the backend's own words: an archive-inner
 * path has no real file behind it, while the `.zip` file ITSELF is a regular file
 * that must be copied, moved, renamed, previewed, and Quick Looked exactly like
 * any other. Sites that operate ON a path use this one; sites that navigate INTO
 * a path use `pathCrossesArchiveBoundary`.
 *
 * Gets sharper the more zip-container formats Cmdr browses: with `.docx` a
 * supported suffix, the wide check here would refuse Quick Look on every Word
 * document, which is what this half exists to prevent.
 */
export function pathInsideArchive(path: string): boolean {
  const segments = path.split('/')
  const boundary = archiveBoundaryIndex(segments)
  if (boundary === -1) return false
  // A trailing slash leaves an empty segment, which is still the archive ROOT —
  // so ask for a non-empty inner component rather than just a longer array.
  return segments.slice(boundary + 1).some((segment) => segment.length > 0)
}

/**
 * The display name of the archive a path is at or inside: the FIRST path segment
 * carrying a supported archive extension (leftmost wins, matching the backend's
 * boundary resolution and `pathCrossesArchiveBoundary`), so `/a/photos.zip/inner/x.jpg`
 * returns `photos.zip`. Falls back to the path's basename when no segment is an
 * archive (a caller should only reach here for an in-archive path, but the
 * fallback keeps it total). Pure, no I/O.
 */
export function archiveNameFromPath(path: string): string {
  const all = path.split('/')
  const boundary = archiveBoundaryIndex(all)
  if (boundary !== -1 && all[boundary].length > 0) return all[boundary]
  const segments = all.filter((s) => s.length > 0)
  return segments.length > 0 ? segments[segments.length - 1] : path
}

/**
 * The root of the archive a path is at or inside: the path up to and including
 * the FIRST archive-extension segment, so `/a/photos.zip/inner/x.jpg` returns
 * `/a/photos.zip` (leftmost wins, as in `folderContainingArchive`). `null` when no
 * segment is an archive. Pure, no I/O.
 */
export function archiveRootOf(path: string): string | null {
  const segments = path.split('/')
  const boundary = archiveBoundaryIndex(segments)
  return boundary === -1 ? null : segments.slice(0, boundary + 1).join('/')
}

/**
 * The real folder on disk that CONTAINS the archive a path is at or inside: the
 * directory holding the FIRST archive-extension segment, so
 * `/a/b/photos.zip/inner/x.jpg` and `/a/b/photos.zip` both return `/a/b`. The
 * leftmost-wins rule matches `pathCrossesArchiveBoundary` and the backend's boundary
 * resolution, so a nested `foo.tar/bar.zip/…` resolves against the outer tar.
 *
 * Returns `'/'` when the archive sits at the filesystem root, and the path
 * unchanged when no segment is an archive (a caller should only reach here for an
 * in-archive path, but the fallback keeps it total). Pure, no I/O.
 */
export function folderContainingArchive(path: string): string {
  const segments = path.split('/')
  const boundary = archiveBoundaryIndex(segments)
  if (boundary === -1) return path
  const parent = segments.slice(0, boundary).join('/')
  return parent === '' ? '/' : parent
}
