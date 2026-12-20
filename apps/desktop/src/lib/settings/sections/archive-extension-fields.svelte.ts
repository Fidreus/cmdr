/**
 * The three extension fields of Settings › Opening files, as one controller: a problem can span
 * rows (the same extension in two lists shows on both), so the rows check together.
 *
 * Each field holds a draft. Typing changes only the draft; leaving the field (`commit`) applies
 * the quiet fixes, checks all three rows, and saves every row that can be saved, as its delta from
 * the built-ins (`archive-extension-lists.ts`). A row with a problem saves nothing and keeps its
 * last saved list. Once a problem shows, typing re-checks, but only to CLEAR it the moment it's
 * fixed: the message under a field is an alert, and one that changed on every keystroke would be
 * read out on every keystroke. A new or different problem waits for the next commit. A stored
 * change from elsewhere (↺, another window) replaces that row's draft.
 *
 * The App bundles row is checked only where the OS has app bundles (`appBundles`): elsewhere it
 * isn't shown, so a clash with it (`.bundle` added to Archives) would be an error nobody can fix.
 */

import {
  ARCHIVE_FORMAT_KEYS,
  diffExtensions,
  extensionsOf,
  formatExtensions,
  formatParsed,
  mergeExtensions,
  parseExtensions,
  validateRows,
  type ArchiveFormatKey,
  type ExtensionDelta,
  type ProblemsByRow,
  type RowProblem,
} from '#lib/file-explorer/pane/opening/archive-extension-lists.js'
import { tString } from '#lib/intl/messages.svelte.js'
import { hasCapability } from '#lib/platform/index.js'
import {
  getSetting,
  getSettingDefinition,
  onSpecificSettingChange,
  resetSetting,
  setSetting,
} from '#lib/settings/index.js'
import { ARCHIVE_EXTENSIONS_SETTING_IDS } from '../archive-extensions-sync'

export interface ArchiveExtensionFields {
  /** The row's field text. */
  text(row: ArchiveFormatKey): string
  /** The row's problem on screen, or `null`. */
  problem(row: ArchiveFormatKey): RowProblem | null
  /** The person typed: `text` is the field's whole new value. */
  input(row: ArchiveFormatKey, text: string): void
  /** The person left the row's field: fix, check, and save what can be saved. */
  commit(row: ArchiveFormatKey): void
  /** Commits every row typed in since its last commit; for teardown, when no blur may come. */
  flush(): void
  /** Follows the stored lists; returns the unsubscribe. */
  follow(): () => void
}

const NO_PROBLEMS: ProblemsByRow = { zip: null, ooxml: null, bundle: null }

/** The field text for a row's stored edits. */
function storedText(row: ArchiveFormatKey, delta: ExtensionDelta): string {
  return formatExtensions(mergeExtensions(row, delta))
}

function sameDelta(a: ExtensionDelta, b: ExtensionDelta): boolean {
  return a.length === b.length && [...a].sort().join('\n') === [...b].sort().join('\n')
}

export function createArchiveExtensionFields(): ArchiveExtensionFields {
  const drafts = $state<Record<ArchiveFormatKey, string>>({
    zip: storedText('zip', getSetting(ARCHIVE_EXTENSIONS_SETTING_IDS.zip)),
    ooxml: storedText('ooxml', getSetting(ARCHIVE_EXTENSIONS_SETTING_IDS.ooxml)),
    bundle: storedText('bundle', getSetting(ARCHIVE_EXTENSIONS_SETTING_IDS.bundle)),
  })
  let problems = $state<ProblemsByRow>(NO_PROBLEMS)
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- bookkeeping for `flush`; nothing renders from it
  const typedSinceCommit = new Set<ArchiveFormatKey>()

  const showsProblems = (): boolean => ARCHIVE_FORMAT_KEYS.some((row) => problems[row] !== null)

  function check(): ProblemsByRow {
    return validateRows({
      zip: parseExtensions(drafts.zip),
      ooxml: parseExtensions(drafts.ooxml),
      bundle: hasCapability('appBundles') ? parseExtensions(drafts.bundle) : [],
    })
  }

  /** The problems after typing: each shown one stays as it is until it's fixed, then goes. */
  function onlyCleared(next: ProblemsByRow): ProblemsByRow {
    return {
      zip: next.zip === null ? null : problems.zip,
      ooxml: next.ooxml === null ? null : problems.ooxml,
      bundle: next.bundle === null ? null : problems.bundle,
    }
  }

  function save(row: ArchiveFormatKey): void {
    const id = ARCHIVE_EXTENSIONS_SETTING_IDS[row]
    const delta = diffExtensions(row, extensionsOf(parseExtensions(drafts[row])))
    if (sameDelta(delta, getSetting(id))) return
    // No edits is the default, not a stored `[]`: the row's ↺ goes away with it.
    if (delta.length === 0) resetSetting(id)
    else setSetting(id, delta)
  }

  function commit(row: ArchiveFormatKey): void {
    typedSinceCommit.delete(row)
    drafts[row] = formatParsed(parseExtensions(drafts[row]))
    problems = check()
    for (const each of ARCHIVE_FORMAT_KEYS) {
      if (problems[each] === null) save(each)
    }
  }

  return {
    text: (row) => drafts[row],
    problem: (row) => problems[row],
    input(row, text) {
      typedSinceCommit.add(row)
      drafts[row] = text
      if (showsProblems()) problems = onlyCleared(check())
    },
    commit,
    flush() {
      for (const row of [...typedSinceCommit]) commit(row)
    },
    follow() {
      const stops = ARCHIVE_FORMAT_KEYS.map((row) =>
        onSpecificSettingChange(ARCHIVE_EXTENSIONS_SETTING_IDS[row], (delta) => {
          drafts[row] = storedText(row, delta)
          typedSinceCommit.delete(row)
          if (showsProblems()) problems = onlyCleared(check())
        }),
      )
      return () => {
        for (const stop of stops) stop()
      }
    },
  }
}

/** What the field says about a problem, in the UI language. */
export function problemMessage(problem: RowProblem): string {
  switch (problem.kind) {
    case 'duplicate': {
      const list = getSettingDefinition(`behavior.archiveExtensions.${problem.otherRow}`)?.label ?? problem.otherRow
      return tString('settings.archiveExtensions.problem.duplicate', { extension: `.${problem.extension}`, list })
    }
    case 'reserved':
      return tString('settings.archiveExtensions.problem.reserved', { extension: `.${problem.extension}` })
    case 'invalid':
      return tString('settings.archiveExtensions.problem.invalid', { text: problem.text })
    case 'onlyDots':
      return tString('settings.archiveExtensions.problem.onlyDots')
  }
}
