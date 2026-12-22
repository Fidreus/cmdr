/**
 * The in-page half of the style dump (`style-dump.spec.ts`): what runs INSIDE a
 * webview to read every visible text element's computed type, and to test each
 * `font-size` / `font-weight` / `color` declaration for redundancy by removing it
 * from the live CSSOM.
 *
 * `styleDumpRuntime` is serialized with `Function.prototype.toString` and evaluated
 * in the page, so it must stay self-contained: no imports, no closures over module
 * state, nothing a transpiler would lower into a helper call. The Node side only
 * sees its JSON results.
 *
 * Decisions (the why lives in `DETAILS.md` § "The style dump"):
 * - "Text element" = a VISIBLE element with its own non-whitespace text node child.
 *   Visible = `checkVisibility` with opacity and `visibility` on, plus a rendered
 *   text box bigger than 1×1 px (that drops `.sr-only`).
 * - A declaration's effect is judged on every element its rule matches, as well as
 *   on the recorded text. If an element's own computed value doesn't move, nothing
 *   inheriting from it can move either, so a container rule that only colours an
 *   SVG icon still reads as "changed".
 * - Removals are cumulative within a surface, judged against the untouched page, so
 *   two rules giving one element the same value can't both pass.
 * - Each removal is judged at the page's own text size AND at `--font-scale: 1.25`,
 *   because at scale 1 a zoom-driven `calc(16px * var(--font-scale))` equals the
 *   browser default and reads as redundant.
 * - Transitions and animations are switched off while reading: a removed `color` on
 *   an element with `transition: color` reads back as the OLD value, which would pass
 *   as "no change", and a toast mid-slide would diff as a change.
 */

/** One visible text element, as the dump records it. */
export interface TextElementReading {
  /** Tag path from `<body>` with `:nth-of-type` and any `data-*id` attributes. */
  path: string
  /** The element's own text, whitespace-collapsed, at most 80 chars. */
  text: string
  classes: string[]
  /** The element's own `svelte-<hash>` class, or the nearest ancestor's. Empty when none. */
  svelteHash: string
  /** Whether `svelteHash` came from the element itself or an ancestor. */
  svelteHashVia: 'self' | 'ancestor' | 'none'
  fontSize: string
  fontWeight: string
  color: string
  lineHeight: string
  /** A heading, a title bar, or the label of a dialog / region. See `DETAILS.md`. */
  isTitle: boolean
  /** Whether any author rule or inline style sets `font-size` on it or an ancestor below `<html>`. */
  authorFontSize: boolean
}

/** Run-specific parts of an id or a text: UUIDs, then digit runs (times, sizes, the fixture dir's timestamp). */
export function stableToken(value: string): string {
  return value.replace(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gi, '*').replace(/\d+/g, '#')
}

/**
 * What two dumps match rows by, within a surface and window: the tag path with its
 * `data-*id` VALUES and the text made run-independent. Two sweeps of one build
 * otherwise disagree on most of the main window, because a pane's
 * `data-listing-id` is a fresh UUID per launch (measured: 36k of 58k rows unmatched,
 * 2026-12-02). The `:nth-of-type` indices stay exact, so the path alone still
 * pins the element.
 */
export function structuralKey(path: string, text: string): string {
  return `${path.replace(/="((?:[^"\\]|\\.)*)"/g, (_m, v: string) => `="${stableToken(v)}"`)}|${stableToken(text)}`
}

/** One JSONL row of the dump: a reading plus where it was seen and which component owns it. */
export interface StyleDumpRow extends TextElementReading {
  surface: string
  window: string
  /** `structuralKey(path, text)`: what `style-dump-compare.ts` matches rows by, within a surface and window. */
  key: string
  /** The owning component, relative to `apps/desktop`; empty when unscoped or unmapped. */
  component: string
}

/** One `font-size` / `font-weight` / `color` declaration, as one surface saw it. */
export interface DeclarationProbe {
  /** Stable within a build, across windows and chunks: media path + selector + property + value. */
  id: string
  /** Every stylesheet carrying a copy, space-separated. */
  sheet: string
  /** The enclosing `@media` / `@supports` / `@layer` preludes, outermost first, joined with ` | `. */
  media: string
  selectorText: string
  property: 'font-size' | 'font-weight' | 'color'
  value: string
  priority: string
  /** Per selector in the list: did it match a recorded element or an ancestor of one HERE. */
  partsMatched: boolean[]
  /** Whether this surface removed it and re-measured. */
  tested: boolean
  /** Whether removing it moved any value. Only meaningful when `tested`. */
  changed: boolean
  /** The first value that moved, for the log: `<tag.class> <prop>: <before> → <after>`. */
  changeSample?: string
  /** Why it was never tested anywhere it appeared: a pseudo-element part, a nested rule. */
  untestable?: string
}

export interface RedundancyArgs {
  /** Declaration ids already proven to change something; they're matched but not re-tested. */
  skip: string[]
}

export interface RedundancyResult {
  declarations: DeclarationProbe[]
  /** Restores that didn't read back identical. Any entry means the live page was left altered. */
  restoreFailures: string[]
  recorded: number
  millis: number
}

/* eslint-disable -- serialized into the page: plain DOM JavaScript by design, typed loosely */
/* oxlint-disable -- same reason, for the type-aware rules */
export function styleDumpRuntime() {
  const PROPS = ['font-size', 'font-weight', 'color'] as const
  const TITLE_SELECTOR = 'h1,h2,h3,h4,h5,h6,[role="heading"],legend,.dialog-title-bar'
  const LABELLED_SURFACES = 'dialog,[role="dialog"],[role="alertdialog"],[role="region"],section,article'
  const PSEUDO_ELEMENT = /::|:(before|after|first-line|first-letter|placeholder|selection|marker)\b/i
  const KILL_MOTION_MARKER = '--cmdr-style-dump-no-motion'
  const FONT_SCALE_PROBE = '1.25'

  /**
   * Switches transitions and animations off until `remove()`, so every read is a
   * value at rest. Inserted through the CSSOM: the app's CSP drops a new inline
   * `<style>` element without a word, which once let every `transition: color` mask
   * its own removal.
   */
  function stopMotion(): { remove: () => void } {
    let motionSheet: CSSStyleSheet | null = null
    for (let i = document.styleSheets.length - 1; i >= 0 && motionSheet === null; i--) {
      try {
        const sheet = document.styleSheets[i]
        sheet.insertRule(
          '*,*::before,*::after{' + KILL_MOTION_MARKER + ':1;transition:none!important;animation:none!important}',
          sheet.cssRules.length,
        )
        motionSheet = sheet
      } catch (e) {
        // A cross-origin or read-only sheet; try the next one.
      }
    }
    return {
      remove(): void {
        if (!motionSheet) return
        for (let i = motionSheet.cssRules.length - 1; i >= 0; i--) {
          const rule = motionSheet.cssRules[i] as CSSStyleRule
          if (rule.style && rule.style.getPropertyValue(KILL_MOTION_MARKER) !== '') motionSheet.deleteRule(i)
        }
      },
    }
  }

  function ownText(el: Element): string {
    let text = ''
    for (let i = 0; i < el.childNodes.length; i++) {
      const node = el.childNodes[i]
      if (node.nodeType === 3) text += node.textContent
    }
    return text.replace(/\s+/g, ' ').trim()
  }

  function isVisibleText(el: Element): boolean {
    const anyEl = el as any
    if (typeof anyEl.checkVisibility === 'function') {
      if (
        !anyEl.checkVisibility({
          checkOpacity: true,
          checkVisibilityCSS: true,
          opacityProperty: true,
          visibilityProperty: true,
        })
      )
        return false
    } else {
      const style = getComputedStyle(el)
      if (style.visibility !== 'visible' || style.display === 'none') return false
    }
    // A visually-hidden box (`.sr-only`: 1×1 with the overflow clipped) on the element or
    // an ancestor hides text whose own box is full size.
    let node: Element | null = el
    while (node && node !== document.body) {
      const rect = node.getBoundingClientRect()
      if ((rect.width <= 1 || rect.height <= 1) && getComputedStyle(node).overflow !== 'visible') return false
      node = node.parentElement
    }
    // The text's own box: a collapsed node isn't on screen.
    for (let i = 0; i < el.childNodes.length; i++) {
      const node = el.childNodes[i]
      if (node.nodeType !== 3 || (node.textContent ?? '').trim() === '') continue
      const range = document.createRange()
      range.selectNodeContents(node)
      const rect = range.getBoundingClientRect()
      if (rect.width > 1 && rect.height > 1) return true
    }
    return false
  }

  function recordedElements(): Element[] {
    const out: Element[] = []
    const all = document.body.querySelectorAll('*')
    for (let i = 0; i < all.length; i++) {
      const el = all[i]
      const tag = el.tagName.toLowerCase()
      if (tag === 'script' || tag === 'style' || tag === 'template' || tag === 'noscript') continue
      if (ownText(el) === '') continue
      if (isVisibleText(el)) out.push(el)
    }
    return out
  }

  function pathOf(el: Element): string {
    const parts: string[] = []
    let node: Element | null = el
    while (node && node !== document.body && node !== document.documentElement) {
      const tag = node.tagName.toLowerCase()
      let nth = 1
      let sib = node.previousElementSibling
      while (sib) {
        if (sib.tagName === node.tagName) nth++
        sib = sib.previousElementSibling
      }
      let ids = ''
      for (let i = 0; i < node.attributes.length; i++) {
        const attr = node.attributes[i]
        if (/^data-(.*-)?(id|testid)$/.test(attr.name)) ids += '[' + attr.name + '=' + JSON.stringify(attr.value) + ']'
      }
      parts.push(tag + ':nth-of-type(' + nth + ')' + ids)
      node = node.parentElement
    }
    return parts.reverse().join(' > ')
  }

  function svelteHashOf(el: Element): { hash: string; via: 'self' | 'ancestor' | 'none' } {
    let node: Element | null = el
    let via: 'self' | 'ancestor' = 'self'
    while (node) {
      for (let i = 0; i < node.classList.length; i++) {
        if (/^svelte-[a-z0-9]+$/.test(node.classList[i])) return { hash: node.classList[i], via }
      }
      node = node.parentElement
      via = 'ancestor'
    }
    return { hash: '', via: 'none' }
  }

  function labelIds(): Set<string> {
    const ids = new Set<string>()
    const labelled = document.querySelectorAll(LABELLED_SURFACES)
    for (let i = 0; i < labelled.length; i++) {
      const value = labelled[i].getAttribute('aria-labelledby')
      if (value) value.split(/\s+/).forEach((id) => ids.add(id))
    }
    return ids
  }

  function isTitle(el: Element, ids: Set<string>): boolean {
    if (el.closest(TITLE_SELECTOR)) return true
    let node: Element | null = el
    while (node) {
      if (node.id && ids.has(node.id)) return true
      node = node.parentElement
    }
    return false
  }

  /** Does this grouping rule apply right now? Unknown kinds count as applying. */
  function applies(rule: any): boolean {
    if (typeof CSSMediaRule !== 'undefined' && rule instanceof CSSMediaRule)
      return matchMedia(rule.conditionText ?? rule.media.mediaText).matches
    if (typeof CSSSupportsRule !== 'undefined' && rule instanceof CSSSupportsRule)
      return CSS.supports(rule.conditionText)
    return true
  }

  function groupLabel(rule: any): string {
    const text: string = rule.cssText ?? ''
    const brace = text.indexOf('{')
    return (brace >= 0 ? text.slice(0, brace) : text).replace(/\s+/g, ' ').trim()
  }

  interface FlatRule {
    rule: CSSStyleRule
    sheet: string
    media: string
    active: boolean
  }

  function sheetKey(sheet: CSSStyleSheet, index: number): string {
    if (sheet.href) return sheet.href.replace(/^.*\//, '').replace(/\?.*$/, '')
    const owner = sheet.ownerNode as Element | null
    return 'inline-' + index + (owner && owner.id ? '#' + owner.id : '')
  }

  function flatRules(): FlatRule[] {
    const out: FlatRule[] = []
    function walk(list: CSSRuleList, sheet: string, media: string[], active: boolean): void {
      for (let i = 0; i < list.length; i++) {
        const rule: any = list[i]
        if (rule instanceof CSSStyleRule) {
          if (rule.style.getPropertyValue(KILL_MOTION_MARKER) !== '') continue
          out.push({ rule, sheet, media: media.join(' | '), active })
          // Nested style rules (CSS nesting the build didn't lower) carry relative selectors
          // `matches` can't take; they're walked for completeness and judged untestable.
          if (rule.cssRules && rule.cssRules.length > 0)
            walk(rule.cssRules, sheet, media.concat(['nested in ' + rule.selectorText]), false)
        } else if (rule.cssRules) {
          walk(rule.cssRules, sheet, media.concat([groupLabel(rule)]), active && applies(rule))
        }
      }
    }
    for (let i = 0; i < document.styleSheets.length; i++) {
      const sheet = document.styleSheets[i]
      let rules: CSSRuleList
      try {
        rules = sheet.cssRules
      } catch (e) {
        continue
      }
      walk(rules, sheetKey(sheet, i), [], !sheet.disabled)
    }
    return out
  }

  /** Splits a selector list at top-level commas. */
  function selectorParts(text: string): string[] {
    const parts: string[] = []
    let depth = 0
    let quote = ''
    let start = 0
    for (let i = 0; i < text.length; i++) {
      const ch = text[i]
      if (quote) {
        if (ch === '\\') i++
        else if (ch === quote) quote = ''
      } else if (ch === '"' || ch === "'") quote = ch
      else if (ch === '(' || ch === '[') depth++
      else if (ch === ')' || ch === ']') depth--
      else if (ch === ',' && depth === 0) {
        parts.push(text.slice(start, i).trim())
        start = i + 1
      }
    }
    parts.push(text.slice(start).trim())
    return parts
  }

  function safeQueryAll(selector: string): Element[] | null {
    try {
      return Array.prototype.slice.call(document.querySelectorAll(selector))
    } catch (e) {
      return null
    }
  }

  function measure(): TextElementReading[] {
    // Values at rest: a toast mid-slide or a colour mid-transition would diff as a change.
    const motion = stopMotion()
    try {
      return measureAtRest()
    } finally {
      motion.remove()
    }
  }

  function measureAtRest(): TextElementReading[] {
    const ids = labelIds()
    // Elements an author rule (or inline style) sizes. Built once per call from the
    // live CSSOM, so "inherited from the browser's 16px" is a fact, not a guess.
    const sized = new Set<Element>()
    const rules = flatRules()
    for (const flat of rules) {
      if (!flat.active || flat.rule.style.getPropertyValue('font-size') === '') continue
      for (const part of selectorParts(flat.rule.selectorText)) {
        if (PSEUDO_ELEMENT.test(part)) continue
        const hits = safeQueryAll(part)
        if (hits) hits.forEach((hit) => sized.add(hit))
      }
    }
    const out: TextElementReading[] = []
    for (const el of recordedElements()) {
      const style = getComputedStyle(el)
      const svelte = svelteHashOf(el)
      let author = false
      let node: Element | null = el
      while (node && node !== document.documentElement) {
        if (sized.has(node) || ((node as HTMLElement).style && (node as HTMLElement).style.fontSize !== '')) {
          author = true
          break
        }
        node = node.parentElement
      }
      out.push({
        path: pathOf(el),
        text: ownText(el).slice(0, 80),
        classes: Array.prototype.slice.call(el.classList),
        svelteHash: svelte.hash,
        svelteHashVia: svelte.via,
        fontSize: style.fontSize,
        fontWeight: style.fontWeight,
        color: style.color,
        lineHeight: style.lineHeight,
        isTitle: isTitle(el, ids),
        authorFontSize: author,
      })
    }
    return out
  }

  function describe(el: Element): string {
    const cls = el.classList.length > 0 ? '.' + Array.prototype.slice.call(el.classList).join('.') : ''
    return el.tagName.toLowerCase() + cls
  }

  function redundancy(args: RedundancyArgs): RedundancyResult {
    const startedAt = Date.now()
    const skip = new Set(args.skip)
    // Motion stops first: a toast still sliding in reads as opacity 0, so `recordedElements()` would skip its text.
    const killMotion = stopMotion()
    const recorded = recordedElements()
    // The recorded elements and every ancestor: a rule matching any of these can reach visible text.
    const reach = new Set<Element>()
    for (const el of recorded) {
      let node: Element | null = el
      while (node && !reach.has(node)) {
        reach.add(node)
        node = node.parentElement
      }
    }

    // A declaration is identified by media + selector + property, NOT by sheet: Vite can
    // ship one component's CSS in two chunks, and removing one copy while the other
    // still applies would read as "no change" for both. So every copy is removed at once.
    interface Group {
      probe: DeclarationProbe
      rules: CSSStyleRule[]
      matchedEls: Set<Element>
    }
    const groups = new Map<string, Group>()
    for (const flat of flatRules()) {
      const rule = flat.rule
      const props = PROPS.filter((p) => rule.style.getPropertyValue(p) !== '')
      if (props.length === 0) continue
      const parts = selectorParts(rule.selectorText)
      const nested = flat.media.indexOf('nested in ') >= 0
      const matchedEls = new Set<Element>()
      const partsMatched = parts.map((part) => {
        if (!flat.active || nested || PSEUDO_ELEMENT.test(part)) return false
        const hits = safeQueryAll(part)
        if (!hits) return false
        let reached = false
        for (const hit of hits) {
          matchedEls.add(hit)
          if (reach.has(hit)) reached = true
        }
        return reached
      })
      for (const prop of props) {
        // The value is part of the identity: two sheets can each carry `html, body { color }`
        // with different values, and those are two declarations, not copies of one.
        const id = flat.media + '|' + rule.selectorText + '|' + prop + '|' + rule.style.getPropertyValue(prop)
        let group = groups.get(id)
        if (!group) {
          group = {
            probe: {
              id,
              sheet: flat.sheet,
              media: flat.media,
              selectorText: rule.selectorText,
              property: prop,
              value: rule.style.getPropertyValue(prop),
              priority: rule.style.getPropertyPriority(prop),
              partsMatched: parts.map(() => false),
              tested: false,
              changed: false,
            },
            rules: [],
            matchedEls: new Set<Element>(),
          }
          groups.set(id, group)
        } else if (group.probe.sheet.split(' ').indexOf(flat.sheet) < 0) {
          group.probe.sheet += ' ' + flat.sheet
        }
        const probe = group.probe
        group.rules.push(rule)
        matchedEls.forEach((el) => group.matchedEls.add(el))
        partsMatched.forEach((m, i) => {
          if (m) probe.partsMatched[i] = true
        })
        if (nested) probe.untestable = 'nested rule (relative selector)'
        else if (parts.some((part) => PSEUDO_ELEMENT.test(part))) probe.untestable = 'pseudo-element selector'
      }
    }

    const declarations: DeclarationProbe[] = []
    const restoreFailures: string[] = []
    const root = document.documentElement
    const rootScale = root.style.getPropertyValue('--font-scale')
    const rootScalePriority = root.style.getPropertyPriority('--font-scale')
    const restoreRootScale = (): void => {
      if (rootScale === '') root.style.removeProperty('--font-scale')
      else root.style.setProperty('--font-scale', rootScale, rootScalePriority)
    }
    // Cumulative: an accepted removal STAYS removed while the next is judged, and every
    // judgement compares against the untouched page. Two rules setting the same value on
    // one element would each pass alone; here the second one judged fails.
    interface Original {
      longhands: { name: string; value: string; priority: string }[]
    }
    const originals = new Map<CSSStyleRule, Original>()
    const order: Group[] = []
    groups.forEach((group) => {
      declarations.push(group.probe)
      const probe = group.probe
      if (!probe.partsMatched.some((m) => m) || skip.has(probe.id) || probe.untestable !== undefined) return
      order.push(group)
      group.rules.forEach((rule) => {
        if (originals.has(rule)) return
        const longhands: Original['longhands'] = []
        for (let i = 0; i < rule.style.length; i++) {
          const name = rule.style[i]
          longhands.push({
            name,
            value: rule.style.getPropertyValue(name),
            priority: rule.style.getPropertyPriority(name),
          })
        }
        originals.set(rule, { longhands })
      })
    })
    order.sort((a, b) => (a.probe.id < b.probe.id ? -1 : a.probe.id > b.probe.id ? 1 : 0))
    // Each removal is judged twice: as the page stands, and at a different text size. At
    // the default `--font-scale: 1`, `calc(16px * var(--font-scale))` equals the browser's
    // own 16px, so a size the zoom setting drives would read as redundant.
    const scales: (string | null)[] = [null, FONT_SCALE_PROBE]
    const readAll = (els: Element[], prop: string, scale: string | null): string[] => {
      if (scale !== null) root.style.setProperty('--font-scale', scale)
      const values = els.map((el) => getComputedStyle(el).getPropertyValue(prop))
      if (scale !== null) restoreRootScale()
      return values
    }
    try {
      // Baselines first, on the untouched page: one per element, property, and scale.
      const baseline = new Map<string, Map<Element, string>>()
      for (const group of order) {
        for (const scale of scales) {
          const key = group.probe.property + '@' + String(scale)
          let values = baseline.get(key)
          if (!values) {
            values = new Map<Element, string>()
            baseline.set(key, values)
          }
          const known = values
          const missing: Element[] = []
          group.matchedEls.forEach((el) => {
            if (!known.has(el)) missing.push(el)
          })
          for (const el of recorded) if (!known.has(el)) missing.push(el)
          const read = readAll(missing, group.probe.property, scale)
          missing.forEach((el, i) => known.set(el, read[i]))
        }
      }
      for (const group of order) {
        const probe = group.probe
        const prop = probe.property
        const targets: Element[] = []
        group.matchedEls.forEach((el) => targets.push(el))
        for (const el of recorded) if (!group.matchedEls.has(el)) targets.push(el)
        group.rules.forEach((rule) => rule.style.removeProperty(prop))
        for (const scale of scales) {
          const before = baseline.get(prop + '@' + String(scale))
          const after = readAll(targets, prop, scale)
          for (let i = 0; i < targets.length && !probe.changed; i++) {
            const was = before ? before.get(targets[i]) : undefined
            if (after[i] !== was) {
              probe.changed = true
              probe.changeSample =
                describe(targets[i]) +
                ' ' +
                prop +
                ': ' +
                String(was) +
                ' → ' +
                after[i] +
                (scale === null ? '' : ' (at --font-scale ' + scale + ')')
            }
          }
          if (probe.changed) break
        }
        // A removal that moved something goes back at once; an accepted one stays out.
        if (probe.changed) {
          group.rules.forEach((rule) => {
            const original = originals.get(rule)
            const longhand = original ? original.longhands.find((l) => l.name === prop) : undefined
            if (longhand) rule.style.setProperty(prop, longhand.value, longhand.priority)
          })
        }
        probe.tested = true
      }
    } finally {
      originals.forEach((original, rule) => {
        // Put back only what was taken out, so nothing else in the rule is reparsed.
        for (const prop of PROPS) {
          const longhand = original.longhands.find((l) => l.name === prop)
          if (longhand && rule.style.getPropertyValue(prop) === '')
            rule.style.setProperty(prop, longhand.value, longhand.priority)
        }
        const drifted = original.longhands
          .filter(
            (l) =>
              rule.style.getPropertyValue(l.name) !== l.value || rule.style.getPropertyPriority(l.name) !== l.priority,
          )
          .map((l) => l.name + ': ' + l.value + ' → ' + rule.style.getPropertyValue(l.name))
        if (rule.style.length !== original.longhands.length) {
          drifted.push(String(original.longhands.length) + ' longhands → ' + String(rule.style.length))
        }
        if (drifted.length > 0) restoreFailures.push(rule.selectorText + ' (' + drifted.join('; ') + ')')
      })
      restoreRootScale()
      killMotion.remove()
    }
    return { declarations, restoreFailures, recorded: recorded.length, millis: Date.now() - startedAt }
  }

  return { measure, redundancy }
}
/* eslint-enable */
/* oxlint-enable */

/** The expression that evaluates `styleDumpRuntime().measure()` in a page. */
export function measureScript(): string {
  return `(${styleDumpRuntime.toString()})().measure()`
}

/** The expression that evaluates `styleDumpRuntime().redundancy(args)` in a page. */
export function redundancyScript(args: RedundancyArgs): string {
  return `(${styleDumpRuntime.toString()})().redundancy(${JSON.stringify(args)})`
}
