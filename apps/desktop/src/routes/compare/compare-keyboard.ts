/**
 * The compare window's keys. Each is a registry command (`Compare window` scope,
 * `lib/commands/sources/compare-window.ts`), matched with `eventMatchesCommand` so a rebinding in
 * Settings moves it and an emptied list turns it off. ❌ Never raw key matching.
 */
import type { CommandId } from '#lib/commands/index.js'
import { eventMatchesCommand } from '#lib/shortcuts/index.js'

/** One of the title bar's four toggles: the three diff options and "Align changes". */
export type CompareOption = 'ignoreWhitespace' | 'ignoreLineEndings' | 'showAll' | 'alignChanges'

export type CompareKeyAction =
  | { kind: 'nextChange' }
  | { kind: 'prevChange' }
  | { kind: 'toggle'; option: CompareOption }

/** Each toggle's command, in title-bar order. */
export const COMPARE_OPTION_COMMANDS = {
  ignoreWhitespace: 'compare.toggleIgnoreWhitespace',
  ignoreLineEndings: 'compare.toggleIgnoreLineEndings',
  showAll: 'compare.toggleShowAll',
  alignChanges: 'compare.toggleAlignChanges',
} as const satisfies Record<CompareOption, CommandId>

const OPTIONS = Object.keys(COMPARE_OPTION_COMMANDS) as CompareOption[]

/** What a keypress asks of the compare view, or `null` when it isn't one of the window's keys. */
export function compareKeyAction(e: KeyboardEvent): CompareKeyAction | null {
  if (eventMatchesCommand(e, 'compare.nextChange')) return { kind: 'nextChange' }
  if (eventMatchesCommand(e, 'compare.prevChange')) return { kind: 'prevChange' }
  const option = OPTIONS.find((o) => eventMatchesCommand(e, COMPARE_OPTION_COMMANDS[o]))
  return option ? { kind: 'toggle', option } : null
}
