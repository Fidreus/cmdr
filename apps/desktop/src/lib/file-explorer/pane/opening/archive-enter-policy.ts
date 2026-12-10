/**
 * Enter-behavior policy for archives and macOS bundles — the single, pure source
 * of truth for "what happens when the user presses Enter on a `.zip` / a `.app` /
 * an OOXML document".
 *
 * Three outcomes: `browse` (step inside like a folder), `open` (hand the file to
 * its external app via LaunchServices), or `ask` (show the Browse | Open popup so
 * the user picks per-Enter). Each format carries its own registry setting
 * (`behavior.archiveEnter.<format>`), rendered in Settings › Behavior › Opening files.
 *
 * This module is a pure leaf (no I/O, no store, no Svelte): the caller reads the live
 * settings and passes the actions in, so the decision is unit-testable in isolation. The
 * one ambient read is the OS's capabilities (`#lib/platform`), fixed per process.
 * Classification is extension-only, mirroring the backend's
 * `has_supported_archive_extension` (the cheap check the listing already ran);
 * the backend magic-byte confirms the real archive at navigation time.
 */

import { hasCapability, type Capability } from '#lib/platform/index.js'
import { hasSupportedArchiveExtension, SUPPORTED_ARCHIVE_SUFFIXES } from '../volume/archive-paths'

/** What pressing Enter does on an archive/bundle/document entry. */
export type EnterAction = 'browse' | 'open' | 'ask'

/** The stable format keys, used both as settings keys and as resolver categories. */
export type ArchiveFormatKey = 'zip' | 'ooxml' | 'bundle'

/**
 * The registry setting that holds one format's action. Spelled as a template type so
 * a descriptor can't name an id that doesn't follow the scheme; that the id also
 * EXISTS in the settings registry (with a matching default) is what
 * `archive-enter-policy.test.ts`'s two-way parity test proves.
 */
export type ArchiveEnterSettingId = `behavior.archiveEnter.${ArchiveFormatKey}`

/**
 * What Enter does, per format. Partial: a format the caller didn't supply falls back
 * to its `defaultAction`, which is also the registry default for its setting, so both
 * paths land on the same answer.
 */
export type EnterBehaviorByFormat = Partial<Record<ArchiveFormatKey, EnterAction>>

/** The entry fields the resolver reads (a subset of `FileEntry`). */
export interface EnterCandidate {
  name: string
  isDirectory: boolean
  /**
   * Backend-computed, extension-only, never true for a directory. Optional to
   * match `FileEntry` (synthetic rows omit it); absent reads as not-an-archive.
   */
  isArchive?: boolean
}

interface FormatDescriptor {
  key: ArchiveFormatKey
  /**
   * The registry setting holding this format's action. Every format has one, so
   * "is this format configurable?" is answered by the format list itself rather
   * than by a flag that could disagree with it.
   */
  settingId: ArchiveEnterSettingId
  /**
   * The extensions (no dot, lowercase) this format covers, as Settings names them in the row's
   * description and search terms. The ONE list: `ooxml` and `bundle` match against it, and `zip`'s
   * is the browsable suffixes the documents group leaves over.
   */
  extensions: readonly string[]
  /** True when an entry belongs to this format. */
  matches: (entry: EnterCandidate) => boolean
  /** The action when the user hasn't chosen one. Must equal the setting's registry default. */
  defaultAction: EnterAction
  /**
   * The OS feature the format exists through, for one only some OSes have. Without it no entry
   * belongs to the format, and its setting declares the same capability, so the row hides too.
   */
  needsCapability?: Capability
}

/**
 * Archive-based documents and app packages users mean as one thing, not a folder: Office files,
 * e-books, comic books (a renamed zip, RAR, 7z, or tar), Java/Android/iOS apps, browser and editor
 * extensions, and Python wheels. ❗ Each must be in the backend's archive suffix table (a test holds
 * this), so Browse really steps inside; one the backend doesn't flag `isArchive` would make Browse
 * quietly launch the app instead.
 */
const OOXML_EXTENSIONS: readonly string[] = [
  'docx',
  'xlsx',
  'pptx',
  'epub',
  'cbz',
  'cbr',
  'cb7',
  'cbt',
  'jar',
  'apk',
  'ipa',
  'xpi',
  'vsix',
  'whl',
]
/** macOS bundle directory extensions (a folder macOS presents as one item). */
const BUNDLE_EXTENSIONS: readonly string[] = ['app', 'bundle', 'framework']
/** The archive formats people know best, named first wherever the list is shown. */
const ZIP_EXTENSIONS_FIRST: readonly string[] = ['zip', '7z', 'rar', 'tar', 'tar.gz']
/**
 * Every browsable archive suffix the documents group doesn't claim, dot dropped (`tar.gz` stays
 * whole): the best-known first, then the rest in the suffix table's order.
 */
const ZIP_EXTENSIONS: readonly string[] = [
  ...ZIP_EXTENSIONS_FIRST,
  ...SUPPORTED_ARCHIVE_SUFFIXES.map((suffix) => suffix.slice(1)).filter(
    (extension) => !OOXML_EXTENSIONS.includes(extension) && !ZIP_EXTENSIONS_FIRST.includes(extension),
  ),
]

/**
 * The format registry, ordered by MATCH SPECIFICITY: `classify` is first-match-wins,
 * so a narrow format must sit above every broader one it would otherwise fall into.
 * (Display order is the section's own business; it hand-renders each row.)
 *
 * - `ooxml`: documents and app packages (`OOXML_EXTENSIONS`) — archives under the hood, but a
 *   document or an app, so Open by default. FIRST because it's a strict subset of `zip`:
 *   these files are real zips, and the moment the backend flags one `isArchive`
 *   the broader zip matcher would swallow it. `archive-enter-policy.test.ts` pins it.
 * - `zip`: true archives Cmdr can browse into, keyed off the backend's `isArchive`
 *   flag (its single source of truth — extension-only, never a directory) so the
 *   two stay in lockstep and future formats (tar/7z) join automatically. Default
 *   Ask (browse or open is a genuine per-file choice).
 * - `bundle`: macOS application/framework bundles. Directories, so browsing already
 *   works; Open launches them via LaunchServices. Default Ask. Only where the OS has app
 *   bundles (`appBundles`): elsewhere a folder named `X.app` is a folder.
 */
export const ARCHIVE_ENTER_FORMATS: readonly FormatDescriptor[] = [
  {
    key: 'ooxml',
    settingId: 'behavior.archiveEnter.ooxml',
    extensions: OOXML_EXTENSIONS,
    matches: (entry) => !entry.isDirectory && hasExtensionIn(entry.name, OOXML_EXTENSIONS),
    defaultAction: 'open',
  },
  {
    key: 'zip',
    settingId: 'behavior.archiveEnter.zip',
    extensions: ZIP_EXTENSIONS,
    matches: (entry) => entry.isArchive === true,
    defaultAction: 'ask',
  },
  {
    key: 'bundle',
    settingId: 'behavior.archiveEnter.bundle',
    extensions: BUNDLE_EXTENSIONS,
    matches: (entry) => entry.isDirectory && hasExtensionIn(entry.name, BUNDLE_EXTENSIONS),
    defaultAction: 'ask',
    needsCapability: 'appBundles',
  },
]

const ENTER_ACTIONS: readonly EnterAction[] = ['browse', 'open', 'ask']

/** The lowercased final extension of `name`, or `undefined` when it has no stem. */
function extensionOf(name: string): string | undefined {
  const dot = name.lastIndexOf('.')
  // `dot <= 0` covers "no dot" and a leading-dot dotfile (`.zip`) with no stem,
  // matching the backend's `Path::extension()` returning `None`.
  if (dot <= 0) return undefined
  return name.slice(dot + 1).toLowerCase()
}

function hasExtensionIn(name: string, extensions: readonly string[]): boolean {
  const ext = extensionOf(name)
  return ext !== undefined && extensions.includes(ext)
}

/** The format an entry belongs to, or `null` when it's an ordinary file/folder. */
function classify(entry: EnterCandidate): FormatDescriptor | null {
  return (
    ARCHIVE_ENTER_FORMATS.find(
      (format) =>
        (format.needsCapability === undefined || hasCapability(format.needsCapability)) && format.matches(entry),
    ) ?? null
  )
}

/**
 * Which format's Enter setting governs an entry, or `null` for an ordinary file or folder. For a
 * caller that needs the format itself: a document package (`ooxml`) is flagged `isArchive` too, so
 * the flag alone can't tell it from an archive a person browses.
 */
export function enterFormatOf(entry: EnterCandidate): ArchiveFormatKey | null {
  return classify(entry)?.key ?? null
}

/**
 * The Enter action for an entry given the per-format actions, or `null` when the entry
 * is neither an archive, a document package, nor a bundle (the caller then does its
 * ordinary open/browse).
 */
export function resolveEnterPolicy(entry: EnterCandidate, behavior: EnterBehaviorByFormat): EnterAction | null {
  const format = classify(entry)
  if (!format) return null
  return behavior[format.key] ?? format.defaultAction
}

/**
 * What Enter does on a FILE whose extension is `extension` (no dot), or `null` when Enter simply
 * opens that type. For the open-with rules, which name extensions, not entries: a rule on a type
 * Enter browses applies to Open in app (⇧⏎) and Open, not to Enter. The pane's own resolution, fed
 * a stand-in name and the backend's `isArchive` rule (`hasSupportedArchiveExtension`), so the two
 * can't disagree. Never a bundle: those are folders, and a rule names files.
 */
export function enterActionForFileExtension(extension: string, behavior: EnterBehaviorByFormat): EnterAction | null {
  if (extension === '') return null
  const name = `file.${extension}`
  return resolveEnterPolicy({ name, isDirectory: false, isArchive: hasSupportedArchiveExtension(name) }, behavior)
}

/**
 * The extensions (no dot, lowercase) one format's Enter setting covers, for Settings to name in
 * the row's description and search terms. The classifier's own list, so the two can't drift.
 */
export function enterFormatExtensions(key: ArchiveFormatKey): readonly string[] {
  return ARCHIVE_ENTER_FORMATS.find((format) => format.key === key)?.extensions ?? []
}

/** Whether `value` is one of the three actions the resolver can return. */
export function isEnterAction(value: unknown): value is EnterAction {
  return typeof value === 'string' && (ENTER_ACTIONS as readonly string[]).includes(value)
}

/**
 * The per-format actions, read through `read` (in practice `getSetting`, which is
 * why this takes the reader rather than importing it: the module stays a pure leaf
 * and the map is trivial to fake in a test).
 *
 * Reads every format, so a newly added one is picked up here for free.
 */
export function enterBehaviorFromSettings(read: (id: ArchiveEnterSettingId) => EnterAction): EnterBehaviorByFormat {
  const behavior: EnterBehaviorByFormat = {}
  for (const format of ARCHIVE_ENTER_FORMATS) {
    behavior[format.key] = read(format.settingId)
  }
  return behavior
}
