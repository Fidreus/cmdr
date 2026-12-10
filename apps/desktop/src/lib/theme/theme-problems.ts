/**
 * Every problem a theme can have, as the Settings status line and the toast render them: Rust's
 * closed `ThemeProblem` (parse and file problems) plus the few only the frontend can find (a font
 * this computer lacks, a pair the real UI paints below its contrast target). Both share one shape,
 * `{ at, kind }`, so one renderer (`ThemeProblemText.svelte`) words them all.
 *
 * Problems are data, never English: the renderer words them through the catalog, and every key or
 * value from the user's file renders as text.
 */

import type { ActiveTheme, TextPosition, ThemeProblem } from '#lib/ipc/bindings.js'

/**
 * A pair the contrast probe checks on real elements, named for what it reads like. `selection*`
 * is a marked file's name: on a plain row, under the cursor, and under the other pane's cursor.
 */
export type ContrastPair =
  | 'paneText'
  | 'mutedText'
  | 'cursorText'
  | 'selectionText'
  | 'selectionCursorText'
  | 'selectionUnfocusedCursorText'
  | 'errorText'
  | 'controlBorder'

/** What the frontend alone can find wrong with a painting theme. */
export type FrontendThemeProblemKind =
  /** No named family in the stack resolves on this computer, so the pane falls back to a generic one. */
  | { type: 'fontNotInstalled'; key: string; stack: string }
  /**
   * A pair paints below its target ratio. `keys` are the TOML keys that feed it (from the key
   * table), so the author knows what to change.
   */
  | { type: 'lowContrast'; pair: ContrastPair; ratio: number; minimum: number; keys: string[] }

export interface FrontendThemeProblem {
  /** Where it points in the file, when the producer knows (a key's line). */
  at: TextPosition | null
  kind: FrontendThemeProblemKind
}

/** Any problem the status line renders. */
export type AnyThemeProblem = ThemeProblem | FrontendThemeProblem

/** A problem that only informs: the theme applies exactly as written (a reserved key). */
export function isInformational(problem: AnyThemeProblem): boolean {
  return problem.kind.type === 'reservedKey'
}

/**
 * The host problems that belong on the status line only: nothing the author's last save did
 * (the file was renamed, absent at launch, the folder is missing, the list is capped, an unknown
 * built-in id). Everything else the host reports means the latest save didn't fully apply.
 */
function isStatusLineOnly(problem: ThemeProblem): boolean {
  switch (problem.kind.type) {
    case 'fileRenamed':
    case 'missingAtStartup':
    case 'folderMissing':
    case 'tooManyFiles':
    case 'unknownBuiltIn':
      return true
    default:
      return false
  }
}

/** Every problem of an answer, the host's (file-level) first, then the parse's, in file order. */
export function problemsOf(theme: ActiveTheme): ThemeProblem[] {
  return [...theme.problems, ...(theme.payload?.problems ?? [])]
}

/** The `file:` selection's file name, or `null` for the house look and the built-ins. */
export function selectedFileName(selection: string): string | null {
  return selection.startsWith('file:') ? selection.slice('file:'.length) : null
}

/**
 * The problems that raise the author's toast: a file theme whose latest read or save didn't fully
 * apply. Empty for the house look and the built-ins, and for a clean file.
 */
export function toastProblems(theme: ActiveTheme): ThemeProblem[] {
  if (selectedFileName(theme.selection) === null) return []
  return problemsOf(theme).filter((problem) => !isInformational(problem) && !isStatusLineOnly(problem))
}

/** Whether the selected file is gone (so "Open file" has nothing to open). */
export function fileIsGone(theme: ActiveTheme): boolean {
  return theme.problems.some((problem) => problem.kind.type === 'fileMissing' || problem.kind.type === 'fileRenamed')
}

/** The mode a one-mode theme lacks, when that mode can show; `null` when every mode it can show has colors. */
export function missingMode(theme: ActiveTheme): 'light' | 'dark' | null {
  const payload = theme.payload
  if (!payload) return null
  const appearance = theme.appearanceOverridden ? 'system' : payload.appearance
  if (appearance !== 'dark' && payload.light === null) return 'light'
  if (appearance !== 'light' && payload.dark === null) return 'dark'
  return null
}
