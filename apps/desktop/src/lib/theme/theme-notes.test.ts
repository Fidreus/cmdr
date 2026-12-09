/**
 * The frontend's own theme problems travel from the window that finds them to the status line
 * through `localStorage`: per source, per selection, and announced to this window's listeners
 * and (by the `storage` event) to every other window's.
 */

import { describe, it, expect, beforeEach, vi } from 'vitest'
import { THEME_NOTES_KEY, onThemeNotesChanged, publishThemeNotes, readThemeNotes } from './theme-notes'
import type { FrontendThemeProblem } from './theme-problems'

const font: FrontendThemeProblem = {
  at: { line: 3, column: 13 },
  kind: { type: 'fontNotInstalled', key: 'pane-font', stack: '"Fira Code", monospace' },
}
const contrast: FrontendThemeProblem = {
  at: null,
  kind: { type: 'lowContrast', pair: 'paneText', ratio: 2.1, minimum: 4.5, keys: ['pane-text'] },
}

beforeEach(() => {
  localStorage.clear()
})

describe('theme notes', () => {
  it('reads back what each source published for the selection', () => {
    publishThemeNotes('file:ocean.toml', 'fonts', [font])
    publishThemeNotes('file:ocean.toml', 'contrast', [contrast])
    expect(readThemeNotes('file:ocean.toml')).toEqual([font, contrast])
  })

  it('lets a source replace only its own list', () => {
    publishThemeNotes('file:ocean.toml', 'fonts', [font])
    publishThemeNotes('file:ocean.toml', 'contrast', [contrast])
    publishThemeNotes('file:ocean.toml', 'fonts', [])
    expect(readThemeNotes('file:ocean.toml')).toEqual([contrast])
  })

  it('drops every list about the previous theme when another one publishes', () => {
    publishThemeNotes('file:ocean.toml', 'fonts', [font])
    publishThemeNotes('retro-blue', 'contrast', [])
    expect(readThemeNotes('file:ocean.toml')).toEqual([])
    expect(readThemeNotes('retro-blue')).toEqual([])
  })

  it('reads a corrupt copy as nothing', () => {
    localStorage.setItem(THEME_NOTES_KEY, '{not json')
    expect(readThemeNotes('file:ocean.toml')).toEqual([])
  })

  it("tells this window's listeners, and follows another window's writes", () => {
    const listener = vi.fn()
    const stop = onThemeNotesChanged(listener)
    publishThemeNotes('file:ocean.toml', 'fonts', [font])
    expect(listener).toHaveBeenCalledTimes(1)
    window.dispatchEvent(new StorageEvent('storage', { key: THEME_NOTES_KEY }))
    expect(listener).toHaveBeenCalledTimes(2)
    window.dispatchEvent(new StorageEvent('storage', { key: 'something-else' }))
    expect(listener).toHaveBeenCalledTimes(2)
    stop()
    publishThemeNotes('file:ocean.toml', 'fonts', [])
    expect(listener).toHaveBeenCalledTimes(2)
  })
})
