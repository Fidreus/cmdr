/**
 * The compare window's keys (`Compare window`): change navigation and the four view toggles in
 * its title bar. Pure data; the window's keydown asks `eventMatchesCommand` for each
 * (`routes/compare/compare-keyboard.ts`). They're chords, not bare letters, but they stay
 * remappable like the viewer's keys: the compare window reads rebindings through the same
 * restricted-window snapshot. They ride no dispatch spine, so `command-handlers/types.ts` exempts
 * exactly this list.
 */
import type { CommandSource } from '../types'
import { sameOnAll } from '../platform-shortcuts'
import type { CommandId } from '../command-ids'
import { BLOCKED_BY_DIALOGS } from '../while-dialog-open'

/** Every compare key command: the window answers them itself, never the main window's spine. */
export const COMPARE_KEY_COMMAND_IDS = [
  'compare.nextChange',
  'compare.prevChange',
  'compare.toggleIgnoreWhitespace',
  'compare.toggleIgnoreLineEndings',
  'compare.toggleShowAll',
  'compare.toggleAlignChanges',
] as const satisfies readonly CommandId[]

/** Every entry shares these: the compare window answers them itself. */
const compareKey = {
  scope: 'Compare window',
  showInPalette: false,
  whileDialogOpen: BLOCKED_BY_DIALOGS,
} as const

export const compareWindowCommands: CommandSource[] = [
  // ⌥↓ / ⌥↑ step between changes: the house "move to the next item" chord
  // (`queue-window.ts`), and plain arrows stay the scroller's own.
  { id: 'compare.nextChange', nameKey: 'commands.compareNextChange.label', shortcuts: sameOnAll('⌥↓'), ...compareKey },
  { id: 'compare.prevChange', nameKey: 'commands.comparePrevChange.label', shortcuts: sameOnAll('⌥↑'), ...compareKey },
  // The title bar's toggles, each printed on its chip: the viewer's search-toggle split (⌘⌥ plus a letter
  // on macOS, Alt plus the letter elsewhere; `docs/notes/windows-port/keymap-decisions.md`). A bare ⌥ letter
  // would type a character on macOS (`physicalKeyCombo`), so it never matches. Free in the scope chain
  // (this window plus `App`): `App` holds ⌘⌥ A, L, and Q, hence G for "Align changes".
  {
    id: 'compare.toggleIgnoreWhitespace',
    nameKey: 'commands.compareToggleIgnoreWhitespace.label',
    shortcuts: { macos: ['⌘⌥W'], windows: ['Alt+W'], linux: ['Alt+W'] },
    ...compareKey,
  },
  {
    id: 'compare.toggleIgnoreLineEndings',
    nameKey: 'commands.compareToggleIgnoreLineEndings.label',
    shortcuts: { macos: ['⌘⌥E'], windows: ['Alt+E'], linux: ['Alt+E'] },
    ...compareKey,
  },
  {
    id: 'compare.toggleShowAll',
    nameKey: 'commands.compareToggleShowAll.label',
    shortcuts: { macos: ['⌘⌥S'], windows: ['Alt+S'], linux: ['Alt+S'] },
    ...compareKey,
  },
  {
    id: 'compare.toggleAlignChanges',
    nameKey: 'commands.compareToggleAlignChanges.label',
    shortcuts: { macos: ['⌘⌥G'], windows: ['Alt+G'], linux: ['Alt+G'] },
    ...compareKey,
  },
]
