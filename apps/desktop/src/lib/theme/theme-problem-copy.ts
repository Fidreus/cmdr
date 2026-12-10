/**
 * Which catalog message words each theme problem, and its params. Pure, so every variant's
 * wording is testable without a DOM; `ThemeProblemText.svelte` renders the result through
 * `<Trans>` (keys and values from the file land as text, inside `<code>`).
 *
 * Numbers go in preformatted (`*Text`), per the catalog rule; a raw `count` rides along only to
 * drive a plural.
 */

import type { MessageKey } from '#lib/intl/keys.gen.js'
import type { TranslationParams } from '#lib/intl/messages.svelte.js'
import { formatInteger, getNumberFormatter } from '#lib/intl/number-format.js'
import { formatConjunctionList } from '#lib/intl/list-format.js'
import { formatRoundSize } from '#lib/units/byte-size.js'
import type { TextPosition } from '#lib/ipc/bindings.js'
import type { AnyThemeProblem } from './theme-problems'

export interface ProblemMessage {
  key: MessageKey
  params: TranslationParams
}

/**
 * A contrast ratio as people read it: one decimal (`3.2`), rounded DOWN, so a pair at 4.47
 * reads "4.4:1, under 4.5:1" rather than "4.5:1, under 4.5:1".
 */
function formatRatio(ratio: number): string {
  return getNumberFormatter({ minimumFractionDigits: 1, maximumFractionDigits: 1 }).format(Math.floor(ratio * 10) / 10)
}

/** The message and params for one problem. Exhaustive over Rust's closed enum and the frontend union. */
// eslint-disable-next-line complexity -- one exhaustive switch, a case per variant, which is its point
export function problemMessage(problem: AnyThemeProblem): ProblemMessage {
  const kind = problem.kind
  switch (kind.type) {
    case 'syntaxProblem':
      return { key: 'settings.theme.problem.syntaxProblem', params: {} }
    case 'unknownKey':
      return kind.suggestion === null
        ? { key: 'settings.theme.problem.unknownKey', params: { key: kind.key } }
        : { key: 'settings.theme.problem.unknownKeySuggestion', params: { key: kind.key, suggestion: kind.suggestion } }
    case 'badColor':
      return { key: 'settings.theme.problem.badColor', params: { key: kind.key, value: kind.value } }
    case 'mustBeOpaque':
      return { key: 'settings.theme.problem.mustBeOpaque', params: { key: kind.key } }
    case 'badFontStack':
      return { key: 'settings.theme.problem.badFontStack', params: { key: kind.key, value: kind.value } }
    case 'outOfRange':
      return {
        key: 'settings.theme.problem.outOfRange',
        params: { key: kind.key, minText: formatInteger(kind.min), maxText: formatInteger(kind.max) },
      }
    case 'badValue':
      return { key: 'settings.theme.problem.badValue', params: { key: kind.key, expected: kind.expected } }
    case 'notAllowedInSection':
      return { key: 'settings.theme.problem.notAllowedInSection', params: { key: kind.key, section: kind.section } }
    case 'unknownBuiltIn':
      return { key: 'settings.theme.problem.unknownBuiltIn', params: { id: kind.id } }
    case 'reservedKey':
      return { key: 'settings.theme.problem.reservedKey', params: { key: kind.key } }
    case 'tooManyProblems':
      return {
        key: 'settings.theme.problem.tooManyProblems',
        params: { count: kind.omitted, countText: formatInteger(kind.omitted) },
      }
    case 'emptyFile':
      return { key: 'settings.theme.problem.emptyFile', params: {} }
    case 'tooLarge':
      // Rust's cap is a decimal amount (256,000 bytes), so it names its own base whatever the size setting.
      return { key: 'settings.theme.problem.tooLarge', params: { sizeText: formatRoundSize(kind.maxBytes, 'si') } }
    case 'notText':
      return { key: 'settings.theme.problem.notText', params: {} }
    case 'notAFile':
      return { key: 'settings.theme.problem.notAFile', params: {} }
    case 'unreadable':
      return { key: 'settings.theme.problem.unreadable', params: {} }
    case 'fileMissing':
      return { key: 'settings.theme.problem.fileMissing', params: {} }
    case 'fileRenamed':
      return { key: 'settings.theme.problem.fileRenamed', params: { newName: kind.newName } }
    case 'missingAtStartup':
      return { key: 'settings.theme.problem.missingAtStartup', params: {} }
    case 'folderMissing':
      return { key: 'settings.theme.problem.folderMissing', params: {} }
    case 'tooManyFiles':
      return { key: 'settings.theme.problem.tooManyFiles', params: { maxText: formatInteger(kind.maxFiles) } }
    case 'fontNotInstalled':
      return { key: 'settings.theme.problem.fontNotInstalled', params: { key: kind.key, stack: kind.stack } }
    case 'lowContrast':
      return {
        key: 'settings.theme.problem.lowContrast',
        params: {
          pair: kind.pair,
          ratioText: formatRatio(kind.ratio),
          minimumText: formatRatio(kind.minimum),
          keys: formatConjunctionList(kind.keys),
        },
      }
  }
}

/** The "Line 12, column 5:" prefix's params, or `null` for a problem with no place in the file. */
export function positionParams(at: TextPosition | null): TranslationParams | null {
  return at === null ? null : { lineText: formatInteger(at.line), columnText: formatInteger(at.column) }
}
