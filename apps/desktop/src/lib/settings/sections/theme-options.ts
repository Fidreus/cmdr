/**
 * The rows of the "Theme" dropdown, from `list_themes`: the house look, the built-ins, every theme
 * file (by its `name`, with the file name added where two share one), then "Open themes folder",
 * an action row the control turns into a pane showing the folder. Pure, so the labels are testable
 * without a DOM.
 */

import type { ThemeList, ThemeListEntry } from '#lib/ipc/bindings.js'
import type { SelectItem } from '#lib/ui/Select.svelte'

/** The action row's value. Never a `theme.active` value: those are `cmdr`, an id, or `file:…`. */
export const OPEN_THEMES_FOLDER_VALUE = 'action:open-themes-folder'

export interface ThemeOptionLabels {
  /** The house look's row ("Cmdr"). */
  house: string
  /** A row whose name another row shares: the name plus the file name. */
  withFileName: (name: string, fileName: string) => string
  /** The action row. */
  openFolder: string
}

function entryLabel(entry: ThemeListEntry, labels: ThemeOptionLabels): string {
  if (entry.source === 'house') return labels.house
  const name = entry.name ?? entry.fileName ?? entry.value
  return entry.showFileName && entry.fileName !== null && entry.name !== null
    ? labels.withFileName(name, entry.fileName)
    : name
}

/** A selection the list doesn't hold (a missing file, an unknown id), shown as itself so the control isn't blank. */
function orphanLabel(selection: string): string {
  return selection.startsWith('file:') ? selection.slice('file:'.length) : selection
}

/** Every row, the current selection included even when the folder no longer holds it. */
export function themeItems(list: ThemeList, selection: string, labels: ThemeOptionLabels): SelectItem[] {
  const items: SelectItem[] = list.entries.map((entry) => ({ value: entry.value, label: entryLabel(entry, labels) }))
  if (!items.some((item) => item.value === selection)) {
    items.push({ value: selection, label: orphanLabel(selection) })
  }
  items.push({ value: OPEN_THEMES_FOLDER_VALUE, label: labels.openFolder })
  return items
}
