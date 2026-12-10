/**
 * A theme's fonts in the main window: the "not installed" note, and handing every pane font
 * change to font metrics (new widths for a new face, stale ones pruned).
 *
 * The availability check is real engine resolution on every OS, with no `cfg`: a Canvas width
 * probe of each named family against the generic fallbacks. A family the engine can't resolve
 * draws in the fallback, so its widths match the fallback's exactly; one that resolves differs
 * from at least one of them. A stack warns only when NONE of its named families resolve (a stack
 * that lists a Mac face, a Windows face, and a Linux face is fine wherever one of them is).
 *
 * Only the main window runs it (`initThemeFonts`): it paints the panes and measures their font,
 * so the probe runs once per theme change, never once per window.
 */

import type { ActiveTheme, ThemePayload } from '#lib/ipc/bindings.js'
import { syncPaneFont } from '#lib/font-metrics/index.js'
import { canvasTextWidth, type TextWidthProbe } from '#lib/font-metrics/pane-font.js'
import { currentTheme, onThemeAdopted, onThemePainted } from './theme'
import { publishThemeNotes } from './theme-notes'
import type { FrontendThemeProblem } from './theme-problems'
import { FONT_STACK, THEME_FONT_STACK_KEYS } from './theme-values'

/** The fallbacks a named family is told apart from: one of each shape, so any real face differs from one. */
const FALLBACKS = ['monospace', 'serif', 'sans-serif'] as const

/** Letters whose widths differ between almost any two faces. */
const PROBE_TEXT = 'mmmmmmmmmmlli1WQ@#0O'
/** Large, so a small difference between two faces shows. */
const PROBE_PX = 72

/** The named families of a stack as Rust re-quotes it (`"SF Mono", "Menlo", monospace` → `SF Mono`, `Menlo`). */
export function namedFamilies(stack: string): string[] {
  if (!FONT_STACK.test(stack)) return []
  return stack
    .split(', ')
    .filter((family) => family.startsWith('"'))
    .map((family) => family.slice(1, -1))
}

/**
 * Whether the engine resolves `family` on this computer: its probe width differs from a
 * fallback's. When the probe can't measure (no Canvas), it says yes, so it never warns falsely.
 */
export function familyResolves(family: string, probe: TextWidthProbe): boolean {
  for (const fallback of FALLBACKS) {
    const base = probe({ font: `${String(PROBE_PX)}px ${fallback}`, text: PROBE_TEXT })
    const named = probe({ font: `${String(PROBE_PX)}px "${family}", ${fallback}`, text: PROBE_TEXT })
    if (!Number.isFinite(base) || !Number.isFinite(named) || named !== base) return true
  }
  return false
}

/**
 * The font-not-installed problems of a theme's fonts: one per stack key (`font`, `pane-font`,
 * `mono-font`) that names families and resolves none of them. A stack of generics only never
 * warns. The payload carries no key positions, so these point at no line.
 */
export function missingFontProblems(fonts: ThemePayload['fonts'], probe: TextWidthProbe): FrontendThemeProblem[] {
  const resolved = new Map<string, boolean>()
  const resolves = (family: string): boolean => {
    let answer = resolved.get(family)
    if (answer === undefined) {
      answer = familyResolves(family, probe)
      resolved.set(family, answer)
    }
    return answer
  }
  const problems: FrontendThemeProblem[] = []
  for (const key of THEME_FONT_STACK_KEYS) {
    const stack = fonts[key]
    if (typeof stack !== 'string') continue
    const families = namedFamilies(stack)
    if (families.length > 0 && !families.some(resolves)) {
      problems.push({ at: null, kind: { type: 'fontNotInstalled', key, stack } })
    }
  }
  return problems
}

/** Checks the adopted theme's fonts and publishes the problems for its selection (an empty list clears them). */
function checkFonts(theme: ActiveTheme, probe: TextWidthProbe): void {
  publishThemeNotes(theme.selection, 'fonts', missingFontProblems(theme.payload?.fonts ?? {}, probe))
}

/**
 * Starts following the theme's fonts in the main window: every paint syncs the pane font (a
 * change re-measures and prunes), and every adopted theme gets its availability check. Returns
 * the teardown.
 */
export function initThemeFonts(probe: TextWidthProbe = canvasTextWidth): () => void {
  const stopPainted = onThemePainted(syncPaneFont)
  const stopAdopted = onThemeAdopted((theme) => {
    checkFonts(theme, probe)
  })
  // The root layout's first paint may have landed before this window's init got here.
  const current = currentTheme()
  if (current) {
    syncPaneFont()
    checkFonts(current, probe)
  }
  return () => {
    stopPainted()
    stopAdopted()
  }
}
