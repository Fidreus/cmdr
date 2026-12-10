import { describe, it, expect } from 'vitest'
import type { ThemeList, ThemeListEntry } from '#lib/ipc/bindings.js'
import { OPEN_THEMES_FOLDER_VALUE, themeItems, type ThemeOptionLabels } from './theme-options'

const labels: ThemeOptionLabels = {
  house: 'Cmdr',
  builtIn: (theme) => `translated ${theme}`,
  withFileName: ({ name, fileName }) => `${name} (${fileName})`,
  openFolder: 'Open themes folder',
}

function entry(partial: Partial<ThemeListEntry> & Pick<ThemeListEntry, 'value'>): ThemeListEntry {
  return { source: 'file', name: null, fileName: null, builtIn: null, showFileName: false, status: 'clean', ...partial }
}

const list: ThemeList = {
  entries: [
    entry({ value: 'cmdr', source: 'house' }),
    entry({ value: 'retro-blue', source: 'builtIn', name: 'Retro blue', builtIn: 'retro-blue' }),
    entry({ value: 'file:a.toml', name: 'Ocean', fileName: 'a.toml', showFileName: true }),
    entry({ value: 'file:b.toml', name: 'Ocean', fileName: 'b.toml', showFileName: true }),
    entry({ value: 'file:untitled.toml', fileName: 'untitled.toml' }),
  ],
  problems: [],
}

describe('themeItems', () => {
  it('lists the house look, the built-ins, the files, then the folder action', () => {
    expect(themeItems(list, 'cmdr', labels)).toEqual([
      { value: 'cmdr', label: 'Cmdr' },
      { value: 'retro-blue', label: 'translated retro-blue' },
      { value: 'file:a.toml', label: 'Ocean (a.toml)' },
      { value: 'file:b.toml', label: 'Ocean (b.toml)' },
      { value: 'file:untitled.toml', label: 'untitled.toml' },
      { value: OPEN_THEMES_FOLDER_VALUE, label: 'Open themes folder', separatorBefore: true },
    ])
  })

  it("names a built-in in the user's language, never by its English TOML name", () => {
    const items = themeItems(list, 'cmdr', labels)
    expect(items.find((item) => item.value === 'retro-blue')?.label).toBe('translated retro-blue')
  })

  it('keeps a selection the folder no longer holds, shown by its file name', () => {
    const items = themeItems(list, 'file:gone.toml', labels)
    expect(items.at(-2)).toEqual({ value: 'file:gone.toml', label: 'gone.toml' })
  })

  it("never lets the action row's value pass for a theme selection", () => {
    expect(OPEN_THEMES_FOLDER_VALUE.startsWith('file:')).toBe(false)
    expect(list.entries.some((e) => e.value === OPEN_THEMES_FOLDER_VALUE)).toBe(false)
  })
})
