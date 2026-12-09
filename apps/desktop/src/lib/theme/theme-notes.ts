/**
 * The frontend's own theme problems (a missing font, a low-contrast pair), carried from the window
 * that finds them to the one that shows them. The main window probes (it paints the panes); the
 * Settings window's status line renders. Both share `localStorage`, and the `storage` event tells
 * every OTHER window about a write, so the status line follows with no IPC and no Rust.
 *
 * Producers publish one list per source after each apply, for the selection that painted; the
 * reader shows a list only while that selection is still the active one, so a stale list from the
 * last theme never lands under the next.
 */

import type { FrontendThemeProblem } from './theme-problems'

/** Versioned: a shape change bumps it, so a stale copy reads as absent. */
export const THEME_NOTES_KEY = 'cmdr.themeNotes.v1'

/** Who found the problems. Each source replaces only its own list. */
export type ThemeNoteSource = 'fonts' | 'contrast'

interface StoredNotes {
  selection: string
  bySource: Partial<Record<ThemeNoteSource, FrontendThemeProblem[]>>
}

const listeners = new Set<() => void>()
let storageListening = false

function storage(): Storage | null {
  try {
    return typeof localStorage === 'undefined' ? null : localStorage
  } catch {
    return null
  }
}

function readStored(): StoredNotes | null {
  const raw = storage()?.getItem(THEME_NOTES_KEY)
  if (!raw) return null
  try {
    const parsed = JSON.parse(raw) as StoredNotes
    return typeof parsed.selection === 'string' && typeof parsed.bySource === 'object' ? parsed : null
  } catch {
    return null
  }
}

function notify(): void {
  for (const listener of listeners) listener()
}

function onStorage(event: StorageEvent): void {
  if (event.key === THEME_NOTES_KEY || event.key === null) notify()
}

/**
 * Replaces `source`'s problems for `selection` (an empty list clears them). A new selection drops
 * every other source's list, since those were about the previous theme.
 */
export function publishThemeNotes(selection: string, source: ThemeNoteSource, problems: FrontendThemeProblem[]): void {
  const store = storage()
  if (!store) return
  const current = readStored()
  const bySource = current?.selection === selection ? { ...current.bySource } : {}
  bySource[source] = problems
  try {
    store.setItem(THEME_NOTES_KEY, JSON.stringify({ selection, bySource } satisfies StoredNotes))
  } catch {
    return // A full or refused storage only costs the status line its notes.
  }
  notify()
}

/** The frontend problems found for `selection`, every source's, or none when they're about another theme. */
export function readThemeNotes(selection: string): FrontendThemeProblem[] {
  const stored = readStored()
  if (stored?.selection !== selection) return []
  return Object.values(stored.bySource).flatMap((problems) => problems ?? [])
}

/** Calls `listener` whenever the notes change, in this window or another. Returns the unsubscribe. */
export function onThemeNotesChanged(listener: () => void): () => void {
  listeners.add(listener)
  if (!storageListening && typeof window !== 'undefined') {
    window.addEventListener('storage', onStorage)
    storageListening = true
  }
  return () => {
    listeners.delete(listener)
    if (listeners.size === 0 && storageListening) {
      window.removeEventListener('storage', onStorage)
      storageListening = false
    }
  }
}
