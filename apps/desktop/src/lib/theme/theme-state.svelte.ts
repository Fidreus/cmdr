/**
 * The theme module's answers as runes, for a component that has to re-render when they move
 * (the Settings rows a theme locks, the status line). Updated after every paint (an answer from
 * Rust, a scheme flip, a forced-colors toggle) and every frontend note.
 */

import type { ActiveTheme } from '#lib/ipc/bindings.js'
import { currentTheme, onThemePainted, themeAccent, themeForcedAppearance, type ThemeAccent } from './theme'
import { onThemeNotesChanged, readThemeNotes } from './theme-notes'
import type { FrontendThemeProblem } from './theme-problems'

export interface ThemeAnswers {
  /** Rust's latest answer, or `null` before the first. */
  readonly theme: ActiveTheme | null
  /** The accent the painting theme sets (`themeAccent`): it locks the App color picker. */
  readonly accent: ThemeAccent | null
  /** The appearance the painting theme forces (`themeForcedAppearance`): it locks Light / Dark / System. */
  readonly forcedAppearance: 'light' | 'dark' | null
  /** The frontend's own problems with the active theme (fonts, contrast), from the window that found them. */
  readonly notes: FrontendThemeProblem[]
}

/** Live answers for a component's lifetime. Call during component init; it unsubscribes on destroy. */
export function useThemeAnswers(): ThemeAnswers {
  let theme = $state<ActiveTheme | null>(currentTheme())
  let accent = $state<ThemeAccent | null>(themeAccent())
  let forcedAppearance = $state<'light' | 'dark' | null>(themeForcedAppearance())
  let notes = $state<FrontendThemeProblem[]>([])

  function refreshNotes(): void {
    notes = theme ? readThemeNotes(theme.selection) : []
  }

  function refresh(): void {
    theme = currentTheme()
    accent = themeAccent()
    forcedAppearance = themeForcedAppearance()
    refreshNotes()
  }

  refreshNotes()
  $effect(() => {
    const stopPainted = onThemePainted(refresh)
    const stopNotes = onThemeNotesChanged(refreshNotes)
    return () => {
      stopPainted()
      stopNotes()
    }
  })

  return {
    get theme() {
      return theme
    },
    get accent() {
      return accent
    },
    get forcedAppearance() {
      return forcedAppearance
    },
    get notes() {
      return notes
    },
  }
}
