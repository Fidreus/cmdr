/**
 * The runtime contrast probe: after a theme paints, the main window measures the pairs people
 * read most (pane text, muted text, cursor and selection text, error text, the control outline)
 * on the real cascade, and lists the ones under their target on Settings' status line, with the
 * theme keys that feed them. The theme still applies: a user theme only warns. The built-ins are
 * gated in CI instead (`scripts/check-a11y-contrast/`, the theme tier).
 *
 * How it measures: a row state (a marked file under the cursor, say) may be nowhere on screen,
 * and the list is virtualized, so each pair gets a stand-in, built from the shared row classes
 * (`src/app-file-list.css`) inside each REAL pane, so the pane's own background, volume tint,
 * and every state rule apply. The stand-in reads its computed `color` / `background-color` (a
 * custom property would read back as an unresolved `color-mix()` string), composites the
 * backgrounds from the ancestors down, then leaves: insert, read, and remove happen in one
 * synchronous pass, so no frame ever shows it.
 */

import type { ActiveTheme, TextPosition, ThemeSection } from '#lib/ipc/bindings.js'
import { getAppLogger } from '#lib/logging/logger.js'
import { contrastRatioRgb, type Rgb } from '#lib/utils/srgb-mix.js'
import { waitForNextPaint } from '#lib/utils/timing.js'
import { over, parseComputedColor } from './computed-color'
import { currentTheme, onThemePainted, themeWindowFill } from './theme'
import { publishThemeNotes } from './theme-notes'
import { selectedFileName, type ContrastPair, type FrontendThemeProblem } from './theme-problems'
import themeKeys from './theme-keys.generated.json'

const log = getAppLogger('theme')

/** WCAG AA: text 4.5:1, a control's outline 3:1. */
const TEXT_TARGET = 4.5
const NON_TEXT_TARGET = 3

/** A file row's state, as the shared row classes spell it. */
interface RowStandIn {
  where: 'row'
  focused: boolean
  selected: boolean
  cursor: boolean
  /** The token a cell paints its text in, or `null` for a name, which inherits the row's color. */
  cellToken: string | null
}

/** Something drawn on the window's own background, outside the panes. */
interface PageStandIn {
  where: 'page'
  /** The tinted surface it sits on, if any. */
  surfaceToken: string | null
  /** What's measured: text in this token, or a 1px outline in it. */
  ink: { kind: 'text' | 'outline'; token: string }
}

interface PairSpec {
  pair: ContrastPair
  minimum: number
  standIn: RowStandIn | PageStandIn
  /**
   * The tokens the pair reads, the ink first: its keys are the public keys that feed these
   * tokens, per the key table, so the author knows what to change.
   */
  tokens: string[]
}

const plainRow = { where: 'row', focused: true, selected: false, cursor: false } as const

export const PAIRS: readonly PairSpec[] = [
  {
    pair: 'paneText',
    minimum: TEXT_TARGET,
    standIn: { ...plainRow, cellToken: null },
    tokens: ['--color-pane-fg', '--color-pane-base-bg'],
  },
  {
    pair: 'mutedText',
    minimum: TEXT_TARGET,
    standIn: { ...plainRow, cellToken: '--color-pane-text-muted' },
    tokens: ['--color-text-secondary', '--color-pane-fg', '--color-pane-base-bg'],
  },
  {
    pair: 'cursorText',
    minimum: TEXT_TARGET,
    standIn: { ...plainRow, cursor: true, cellToken: null },
    tokens: ['--color-cursor-fg', '--color-cursor-active'],
  },
  {
    pair: 'selectionText',
    minimum: TEXT_TARGET,
    standIn: { ...plainRow, selected: true, cellToken: '--color-selection-fg' },
    tokens: ['--color-selection-fg-primary', '--color-pane-base-bg'],
  },
  {
    pair: 'selectionCursorText',
    minimum: TEXT_TARGET,
    standIn: { ...plainRow, selected: true, cursor: true, cellToken: '--color-selection-fg' },
    tokens: ['--color-selection-fg-cursor', '--color-cursor-active'],
  },
  {
    pair: 'selectionUnfocusedCursorText',
    minimum: TEXT_TARGET,
    standIn: { ...plainRow, focused: false, selected: true, cursor: true, cellToken: '--color-selection-fg' },
    // No public key paints this red on its own: `selection-text` is the one that moves it.
    tokens: ['--color-selection-fg-primary', '--color-cursor-inactive'],
  },
  {
    pair: 'errorText',
    minimum: TEXT_TARGET,
    standIn: { where: 'page', surfaceToken: '--color-error-bg', ink: { kind: 'text', token: '--color-error-text' } },
    // Error text is completion's pick from `danger`; `danger` is the key that moves it.
    tokens: ['--color-error', '--color-bg-primary'],
  },
  {
    pair: 'controlBorder',
    minimum: NON_TEXT_TARGET,
    standIn: { where: 'page', surfaceToken: null, ink: { kind: 'outline', token: '--color-control-border' } },
    tokens: ['--color-control-border', '--color-bg-primary'],
  },
]

/** What the probe reads off an element: the engine's `getComputedStyle`, or a stub in tests. */
export type StyleSource = (
  element: Element,
) => Pick<CSSStyleDeclaration, 'color' | 'backgroundColor' | 'borderTopColor'>

const computedStyles: StyleSource = (element) => getComputedStyle(element)

/** One pair, measured: its lowest ratio across the panes, or `null` when nothing could be read. */
export interface Measurement {
  pair: ContrastPair
  minimum: number
  ratio: number | null
}

/** Marks every stand-in, for the inspector and for tests. */
export const STAND_IN_ATTRIBUTE = 'data-theme-contrast-probe'

const HIDDEN_STYLE: Record<string, string> = {
  position: 'absolute',
  'inset-block-start': '0',
  'inset-inline-start': '0',
  visibility: 'hidden',
  'pointer-events': 'none',
}

function element(doc: Document, tag: string, classes: string[], style: Record<string, string> = {}): HTMLElement {
  const node = doc.createElement(tag)
  for (const name of classes) node.classList.add(name)
  for (const [property, value] of Object.entries(style)) node.style.setProperty(property, value)
  return node
}

/** The stand-in for one pair, its root (to insert) and the element whose ink is measured. */
function buildStandIn(doc: Document, standIn: RowStandIn | PageStandIn): { root: HTMLElement; ink: HTMLElement } {
  if (standIn.where === 'row') {
    const container = element(
      doc,
      'div',
      standIn.focused ? ['full-list-container', 'is-focused'] : ['full-list-container'],
      HIDDEN_STYLE,
    )
    const rowClasses = ['file-entry']
    if (standIn.selected) rowClasses.push('is-selected')
    if (standIn.cursor) rowClasses.push('is-under-cursor')
    const row = element(doc, 'div', rowClasses)
    const cell = element(doc, 'span', [], standIn.cellToken ? { color: `var(${standIn.cellToken})` } : {})
    cell.textContent = 'Ag'
    row.append(cell)
    container.append(row)
    return finish(container, cell)
  }
  const surface = element(doc, 'div', [], {
    ...HIDDEN_STYLE,
    ...(standIn.surfaceToken ? { 'background-color': `var(${standIn.surfaceToken})` } : {}),
  })
  const ink = element(
    doc,
    'span',
    [],
    standIn.ink.kind === 'text'
      ? { color: `var(${standIn.ink.token})` }
      : {
          display: 'inline-block',
          'border-style': 'solid',
          'border-width': '1px',
          'border-color': `var(${standIn.ink.token})`,
        },
  )
  ink.textContent = 'Ag'
  surface.append(ink)
  return finish(surface, ink)
}

function finish(root: HTMLElement, ink: HTMLElement): { root: HTMLElement; ink: HTMLElement } {
  root.setAttribute(STAND_IN_ATTRIBUTE, '')
  root.setAttribute('aria-hidden', 'true')
  return { root, ink }
}

/**
 * What's under `from`, as the screen shows it: every ancestor's background from the first opaque
 * one down, over `base` (the window's own fill) when none is opaque. `null` when one doesn't read.
 */
function groundUnder(from: Element, styles: StyleSource, base: Rgb): Rgb | null {
  const layers = []
  for (let node: Element | null = from; node; node = node.parentElement) {
    const layer = parseComputedColor(styles(node).backgroundColor)
    if (!layer) return null
    if (layer.a > 0) layers.push(layer)
    if (layer.a >= 1) break
  }
  return layers.reduceRight<Rgb>((under, layer) => over(layer, under), base)
}

/** One stand-in's ratio, or `null` when a color doesn't read. */
function ratioOf(standIn: RowStandIn | PageStandIn, ink: HTMLElement, styles: StyleSource, base: Rgb): number | null {
  const outline = standIn.where === 'page' && standIn.ink.kind === 'outline'
  const inkColor = parseComputedColor(outline ? styles(ink).borderTopColor : styles(ink).color)
  // An outline sits beside its element's box, so what's under it starts at the parent.
  const groundFrom = outline ? ink.parentElement : ink
  const ground = inkColor && groundFrom ? groundUnder(groundFrom, styles, base) : null
  if (!inkColor || !ground) return null
  return contrastRatioRgb(over(inkColor, ground), ground)
}

/**
 * Measures every pair now, in one synchronous pass: each row pair in every pane, each page pair
 * on the window's background. Leaves the document as it found it.
 */
export function measureContrast(doc: Document, styles: StyleSource, base: Rgb): Measurement[] {
  const panes = [...doc.querySelectorAll('.file-pane')]
  const page = doc.querySelector('.page-wrapper') ?? doc.body
  return PAIRS.map(({ pair, minimum, standIn }) => {
    const hosts = standIn.where === 'row' ? panes : [page]
    let ratio: number | null = null
    for (const host of hosts) {
      const { root, ink } = buildStandIn(doc, standIn)
      host.append(root)
      try {
        const measured = ratioOf(standIn, ink, styles, base)
        if (measured !== null) ratio = ratio === null ? measured : Math.min(ratio, measured)
      } finally {
        root.remove()
      }
    }
    return { pair, minimum, ratio }
  })
}

/** The public keys that feed `tokens`, in their order, from the key table. */
export function keysFeeding(tokens: string[]): string[] {
  return tokens.flatMap((token) =>
    themeKeys.keys.filter((key) => key.public && key.type === 'color' && key.cssToken === token).map((key) => key.key),
  )
}

/**
 * Where the author set the first of `keys` that paints in `section`'s mode: the mode's own
 * section wins over the top level, as it does in the merge. `null` when the file set none of
 * them (the pair derives from the house or another key).
 */
function positionOf(theme: ActiveTheme, keys: string[], section: ThemeSection): TextPosition | null {
  const statuses = theme.payload?.statuses ?? []
  for (const key of keys) {
    const status =
      statuses.find((s) => s.key === key && s.section === section && s.outcome === 'applied') ??
      statuses.find((s) => s.key === key && s.section === 'top' && s.outcome === 'applied')
    if (status) return status.at
  }
  return null
}

/**
 * The problems a set of measurements means for `theme`: each pair under its target, with its
 * keys and, for a file theme, the line of the first key the author set. A built-in's positions
 * point into its own TOML, which the author doesn't have, so they stay out.
 */
export function contrastProblems(
  theme: ActiveTheme,
  measurements: Measurement[],
  section: 'light' | 'dark',
): FrontendThemeProblem[] {
  const isFile = selectedFileName(theme.selection) !== null
  return measurements.flatMap(({ pair, minimum, ratio }) => {
    if (ratio === null || ratio >= minimum) return []
    const spec = PAIRS.find((candidate) => candidate.pair === pair)
    const keys = keysFeeding(spec?.tokens ?? [])
    return [
      {
        at: isFile ? positionOf(theme, keys, section) : null,
        kind: { type: 'lowContrast', pair, ratio, minimum, keys },
      },
    ]
  })
}

function windowBase(dark: boolean): Rgb {
  const fill = themeWindowFill()
  if (fill) return { r: fill[0], g: fill[1], b: fill[2] }
  return dark ? { r: 0, g: 0, b: 0 } : { r: 255, g: 255, b: 255 }
}

/** Bumped by every paint and by `stop`, so a probe queued for an older paint drops out. */
let generation = 0
let paneWatch: MutationObserver | null = null

function stopPaneWatch(): void {
  paneWatch?.disconnect()
  paneWatch = null
}

/** Runs `then` once the panes exist: at launch the theme can paint before they mount. */
function whenPanesExist(then: () => void): void {
  if (document.querySelector('.file-pane')) {
    then()
    return
  }
  stopPaneWatch()
  paneWatch = new MutationObserver(() => {
    if (!document.querySelector('.file-pane')) return
    stopPaneWatch()
    then()
  })
  paneWatch.observe(document.body, { childList: true, subtree: true })
}

/** Off the critical path: after the paint lands, when the main thread is idle. */
function whenIdle(run: () => void): void {
  void waitForNextPaint(500).then(() => {
    if (typeof requestIdleCallback === 'function') requestIdleCallback(run, { timeout: 2000 })
    else setTimeout(run, 0)
  })
}

function probe(ticket: number): void {
  if (ticket !== generation) return
  const theme = currentTheme()
  if (!theme) return
  const painting = document.documentElement.getAttribute('data-theme')
  if (painting !== 'light' && painting !== 'dark') {
    // The house look, forced colors, or a mode the theme has no colors for: nothing to warn about.
    publishThemeNotes(theme.selection, 'contrast', [])
    return
  }
  whenPanesExist(() => {
    if (ticket !== generation) return
    const measurements = measureContrast(document, computedStyles, windowBase(painting === 'dark'))
    for (const { pair, ratio } of measurements) {
      if (ratio === null) log.warn("Contrast probe couldn't read {pair}'s colors, so it's unchecked", { pair })
    }
    publishThemeNotes(theme.selection, 'contrast', contrastProblems(theme, measurements, painting))
  })
}

/**
 * Starts the probe in the main window (where the panes paint): once per paint, after it. Returns
 * the teardown.
 */
export function initThemeContrastProbe(): () => void {
  const stopListening = onThemePainted(() => {
    const ticket = ++generation
    whenIdle(() => {
      probe(ticket)
    })
  })
  if (currentTheme()) {
    const ticket = ++generation
    whenIdle(() => {
      probe(ticket)
    })
  }
  return () => {
    generation++
    stopPaneWatch()
    stopListening()
  }
}
