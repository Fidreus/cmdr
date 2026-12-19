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
 * No I/O and no settings store: the caller reads the live actions and passes them in, so the
 * decision is unit-testable in isolation. Two ambient reads: the OS's capabilities
 * (`#lib/platform`), fixed per process, and each row's extension list after the person's edits
 * (`archive-extension-state.svelte.ts`; the built-ins live in `archive-extension-lists.ts`).
 * Classification is extension-only, mirroring the backend's
 * `has_supported_archive_extension` (the cheap check the listing already ran);
 * the backend magic-byte confirms the real archive at navigation time.
 */

import { hasCapability, type Capability } from '#lib/platform/index.js'
import { hasSupportedArchiveExtension } from '../volume/archive-paths'
import type { ArchiveFormatKey } from './archive-extension-lists'
import { rowExtensions } from './archive-extension-state.svelte'

export type { ArchiveFormatKey } from './archive-extension-lists'

/** What pressing Enter does on an archive/bundle/document entry. */
export type EnterAction = 'browse' | 'open' | 'ask'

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
 * The format registry, ordered by MATCH SPECIFICITY: `classify` is first-match-wins,
 * so a narrow format must sit above every broader one it would otherwise fall into.
 * (Display order is the section's own business; it hand-renders each row.)
 *
 * - `ooxml`: documents and app packages (the row's list, `archive-extension-lists.ts`) — archives
 *   under the hood, but a document or an app, so Open by default. FIRST because it's a strict
 *   subset of `zip`: these files are real zips, and the moment the backend flags one `isArchive`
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
    // The backend's `isArchive` too: a name in the row the backend doesn't browse (a built-in
    // taken off both rows, a folder named like one) is a plain file, ❌ never a document.
    matches: (entry) => entry.isArchive === true && archiveRowOf(entry.name) === 'ooxml',
    defaultAction: 'open',
  },
  {
    key: 'zip',
    settingId: 'behavior.archiveEnter.zip',
    matches: (entry) => entry.isArchive === true,
    defaultAction: 'ask',
  },
  {
    key: 'bundle',
    settingId: 'behavior.archiveEnter.bundle',
    matches: (entry) =>
      entry.isDirectory && rowExtensions('bundle').some((extension) => nameEndsWith(entry.name, extension)),
    defaultAction: 'ask',
    needsCapability: 'appBundles',
  },
]

const ENTER_ACTIONS: readonly EnterAction[] = ['browse', 'open', 'ask']

/** Whether `name` ends with `.extension` (case-insensitive) and has a stem before it. */
function nameEndsWith(name: string, extension: string): boolean {
  const lower = name.toLowerCase()
  // `>` rather than `>=`: a leading-dot dotfile (`.zip`) has no stem, as in the backend.
  return lower.length > extension.length + 1 && lower.endsWith(`.${extension}`)
}

/**
 * Which archive row claims a file name: the row holding the LONGEST extension the name ends with,
 * so `x.tar.gz` follows `tar.gz`, never a `gz` someone moved to the other row. `null` when neither
 * row names it.
 */
function archiveRowOf(name: string): 'zip' | 'ooxml' | null {
  let best: { row: 'zip' | 'ooxml'; length: number } | null = null
  for (const row of ['zip', 'ooxml'] as const) {
    for (const extension of rowExtensions(row)) {
      if (nameEndsWith(name, extension) && (best === null || extension.length > best.length)) {
        best = { row, length: extension.length }
      }
    }
  }
  return best?.row ?? null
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
 * The extensions (no dot, lowercase) one format's Enter setting covers now, the person's edits
 * included, for Settings to name in the row's description and search terms. The classifier's own
 * list, so the two can't drift.
 */
export function enterFormatExtensions(key: ArchiveFormatKey): readonly string[] {
  return rowExtensions(key)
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
