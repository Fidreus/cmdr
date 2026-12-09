/**
 * Which font the pane rows render in, as the font metrics cache names it, and the signal that it
 * changed.
 *
 * The family part of a font ID (`family-weight-size`) is `system` while the pane renders in the
 * look's own `--font-system` (the house stack, Segoe UI under the Windows look), else a short
 * stable hash of a RESOLVED-font fingerprint: the stack plus Canvas widths of a probe string in
 * it. Widths, because a stack names fonts this computer may or may not have: installing or
 * removing one changes what the stack resolves to, so it changes the ID, and Rust's width cache
 * can't serve the old face's widths for it.
 *
 * Its own module (not `index.ts`) so the width measurers can follow the signal without pulling
 * in the IPC half.
 */

import { houseFontSystem, paneFontFamily } from './pane-font-size'

/** Measures `text` in a Canvas `font` shorthand; `NaN` where there's no Canvas (jsdom). */
export type TextWidthProbe = (sample: { font: string; text: string }) => number

/** Letters whose widths tell faces apart: narrow and wide Latin, digits, punctuation, a non-Latin pair. */
const FINGERPRINT_TEXT = 'mmmmmmmmmmlli1WQ@#0O.,ÅäΩ文'
/** Large, so a sub-pixel difference between two faces shows in the widths. */
const FINGERPRINT_FONT_PX = 72

let probeContext: CanvasRenderingContext2D | null | undefined

/** The real probe: one Canvas, created on first use, on the main thread (a handful of `measureText` calls). */
export const canvasTextWidth: TextWidthProbe = ({ font, text }) => {
  if (probeContext === undefined) {
    probeContext = typeof document === 'undefined' ? null : document.createElement('canvas').getContext('2d')
  }
  if (!probeContext) return Number.NaN
  probeContext.font = font
  return probeContext.measureText(text).width
}

/** A stack as a comparable string: quotes dropped, lowercase, single spaces after commas. */
export function normalizeStack(stack: string): string {
  return stack
    .split(',')
    .map((family) =>
      family
        .trim()
        .replace(/^['"]|['"]$/g, '')
        .toLowerCase(),
    )
    .filter((family) => family !== '')
    .join(', ')
}

/** FNV-1a over the UTF-16 units, as eight hex digits: short, stable across runs, no `-` (the ID's separator). */
export function shortHash(text: string): string {
  let hash = 0x811c9dc5
  for (let i = 0; i < text.length; i++) {
    hash ^= text.charCodeAt(i)
    hash = Math.imul(hash, 0x01000193) >>> 0
  }
  return hash.toString(16).padStart(8, '0')
}

/** What a stack resolves to on this computer: the stack itself plus the probe's width in it. */
export function fontFingerprint(stack: string, probe: TextWidthProbe): string {
  const width = probe({ font: `400 ${String(FINGERPRINT_FONT_PX)}px ${stack}`, text: FINGERPRINT_TEXT })
  return `${normalizeStack(stack)}|${Number.isFinite(width) ? width.toFixed(3) : 'unmeasured'}`
}

/** The family part of a font ID for `stack`: `system` for the look's own stack, else the fingerprint's hash. */
export function familyIdFor(stack: string, houseStack: string, probe: TextWidthProbe): string {
  return normalizeStack(stack) === normalizeStack(houseStack) ? 'system' : shortHash(fontFingerprint(stack, probe))
}

/** Family IDs by stack, so a width query doesn't re-probe. Forgotten on every pane font sync. */
const familyIdByStack = new Map<string, string>()
/**
 * Stacks by family ID, so a measurement for an ID (the eager pass, Brief's fill-in) measures the
 * stack that ID was made for, even after the theme moved on: a hash can't be turned back into a
 * family. Kept for the session; a theme switch adds one entry.
 */
const stackByFamilyId = new Map<string, string>()

/** The family part of the pane's font ID right now (`system` or a hash), from the resolved `--font-pane`. */
export function paneFamilyId(probe: TextWidthProbe = canvasTextWidth): string {
  const stack = paneFontFamily()
  let id = familyIdByStack.get(stack)
  if (id === undefined) {
    id = familyIdFor(stack, houseFontSystem(), probe)
    familyIdByStack.set(stack, id)
  }
  stackByFamilyId.set(id, stack)
  return id
}

/** The stack a family ID was made for, or `undefined` for one this session never made. */
export function stackForFamilyId(familyId: string): string | undefined {
  return stackByFamilyId.get(familyId)
}

/** Drops the memo, so the next ID re-probes: what a font install between two theme paints needs. */
export function forgetPaneFamilyIds(): void {
  familyIdByStack.clear()
}

const listeners = new Set<() => void>()

/**
 * Calls `listener` when the pane's font (family or weight) changed, after the new tokens apply:
 * the width measurers drop their cached fonts, and the lists re-measure. Text size changes have
 * their own signal (`onDebouncedScaleChange`). Returns the unsubscribe.
 */
export function onPaneFontChanged(listener: () => void): () => void {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

/** Tells every listener the pane font changed. `index.ts::syncPaneFont` calls it. */
export function notifyPaneFontChanged(): void {
  for (const listener of listeners) listener()
}

/** Test seam. */
export function resetPaneFontForTests(): void {
  familyIdByStack.clear()
  stackByFamilyId.clear()
  probeContext = undefined
}
