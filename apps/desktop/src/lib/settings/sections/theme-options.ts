/**
 * The rows of the "Theme" dropdown, from `list_themes`: the house look, the built-ins, every theme
 * file (by its `name`, with the file name added where two share one), then, below a separator,
 * "Open themes folder", an action row the control turns into a pane showing the folder. Pure, so the labels are testable
 * without a DOM.
 */

import type { BuiltInTheme, ThemeList, ThemeListEntry } from '#lib/ipc/bindings.js'
import type { MessageKey } from '#lib/intl/keys.gen.js'

/** The action row's value. Never a `theme.active` value: those are `cmdr`, an id, or `file:…`. */
export const OPEN_THEMES_FOLDER_VALUE = 'action:open-themes-folder'

/**
 * Each built-in's name in the user's language: its TOML `name` is English, and a user file's name
 * is the author's to choose, so only the built-ins are translated. A new built-in is a compile
 * error here until it has one.
 */
export const BUILT_IN_NAME_KEYS: Record<BuiltInTheme, MessageKey> = {
  'retro-blue': 'settings.theme.option.builtIn.retroBlue',
  'classic-gray': 'settings.theme.option.builtIn.classicGray',
}

/**
 * One dropdown row. Structurally a `SelectItem` (`#lib/ui/Select.svelte`), spelled out here: a type
 * reaching out of a `.svelte` module block doesn't resolve for the TS-aware lint pass over `.ts` files.
 */
export interface ThemeItem {
  value: string
  label: string
  separatorBefore?: boolean
}

export interface ThemeOptionLabels {
  /** The house look's row ("Cmdr"). */
  house: string
  /** A built-in's row, by its id. */
  builtIn: (theme: BuiltInTheme) => string
  /** A row whose name another row shares: the name plus the file name. */
  withFileName: (row: { name: string; fileName: string }) => string
  /** The action row. */
  openFolder: string
}

function entryLabel(entry: ThemeListEntry, labels: ThemeOptionLabels): string {
  if (entry.source === 'house') return labels.house
  if (entry.builtIn !== null) return labels.builtIn(entry.builtIn)
  const name = entry.name ?? entry.fileName ?? entry.value
  return entry.showFileName && entry.fileName !== null && entry.name !== null
    ? labels.withFileName({ name, fileName: entry.fileName })
    : name
}

/** A selection the list doesn't hold (a missing file, an unknown id), shown as itself so the control isn't blank. */
function orphanLabel(selection: string): string {
  return selection.startsWith('file:') ? selection.slice('file:'.length) : selection
}

/** Every row, the current selection included even when the folder no longer holds it. */
export function themeItems(list: ThemeList, selection: string, labels: ThemeOptionLabels): ThemeItem[] {
  const items: ThemeItem[] = list.entries.map((entry) => ({ value: entry.value, label: entryLabel(entry, labels) }))
  if (!items.some((item) => item.value === selection)) {
    items.push({ value: selection, label: orphanLabel(selection) })
  }
  // A line sets the action apart from the themes, as a macOS pop-up does with its "Other…" row.
  items.push({ value: OPEN_THEMES_FOLDER_VALUE, label: labels.openFolder, separatorBefore: true })
  return items
}
