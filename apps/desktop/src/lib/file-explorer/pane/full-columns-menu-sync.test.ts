/**
 * `autoColumnWidthsOf` and `visibleColumnsOf`: the one answer the header popup, the View
 * menu's column rows, and the palette commands read for whether a tab's Full-view columns
 * are the user's to set.
 */
import { describe, expect, it, vi } from 'vitest'

vi.mock('#lib/tauri-commands/index.js', async (importOriginal) => ({
  ...(await importOriginal<typeof import('#lib/tauri-commands/index.js')>()),
  updateAutoColumnWidthsMenu: vi.fn(),
  updateVisibleColumnsMenu: vi.fn(),
}))

import { autoColumnWidthsOf, visibleColumnsOf } from './full-columns-menu-sync.svelte'

const manual = { mode: 'manual', widths: { name: 200, ext: 40, size: 70, date: 120 } } as const
const visibleColumns = new Set(['tags', 'date'] as const)

describe('autoColumnWidthsOf', () => {
  it('reads the mode in Full view', () => {
    expect(autoColumnWidthsOf({ viewMode: 'full', path: '/Users/test', columnWidths: { mode: 'auto' } })).toBe(true)
    expect(autoColumnWidthsOf({ viewMode: 'full', path: '/Users/test', columnWidths: manual })).toBe(false)
  })

  it('has no answer in Brief view', () => {
    expect(autoColumnWidthsOf({ viewMode: 'brief', path: '/Users/test', columnWidths: manual })).toBeNull()
  })

  it('has no answer on a search-results pane', () => {
    expect(
      autoColumnWidthsOf({ viewMode: 'full', path: 'search-results://abc', columnWidths: { mode: 'auto' } }),
    ).toBeNull()
  })
})

describe('visibleColumnsOf', () => {
  it('reads the tab’s set in Full view', () => {
    expect(visibleColumnsOf({ viewMode: 'full', path: '/Users/test', visibleColumns })).toBe(visibleColumns)
  })

  it('has no answer in Brief view or on a search-results pane, so the toggles grey out', () => {
    expect(visibleColumnsOf({ viewMode: 'brief', path: '/Users/test', visibleColumns })).toBeNull()
    expect(visibleColumnsOf({ viewMode: 'full', path: 'search-results://abc', visibleColumns })).toBeNull()
  })
})
