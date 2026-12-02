/**
 * Pure halves of the style-dump CLIs: diffing two dumps, the browser-default report,
 * and deleting declarations from a source file. The sweep that produces the inputs is
 * `test/e2e-playwright/style-dump.spec.ts`; the whole flow is in
 * `test/e2e-playwright/DETAILS.md` § "The style dump".
 */

import { stableToken, structuralKey, type StyleDumpRow } from '../test/e2e-playwright/style-dump-probe.ts'
import { indexSourceDeclarations, type SourceDeclaration } from '../test/e2e-playwright/style-dump-source.ts'

/** The properties a dump records, in report order. */
const DIFFED = ['fontSize', 'fontWeight', 'color', 'lineHeight'] as const

export function parseDump(jsonl: string): StyleDumpRow[] {
  return jsonl
    .split('\n')
    .filter((line) => line.trim() !== '')
    .map((line) => JSON.parse(line) as StyleDumpRow)
}

/** Recomputed from `path` and `text` rather than read from `key`, so dumps from older runs still match. */
function rowKey(row: StyleDumpRow): string {
  return structuralKey(row.path, row.text)
}

function rowId(row: StyleDumpRow): string {
  return `${row.surface}@${stableToken(row.window)}|${rowKey(row)}`
}

/** One element whose computed type moved, wherever it was seen. */
export interface ElementChange {
  component: string
  /** The element, short: `span.label "Options"`. */
  element: string
  /** `fontSize: 16px → 14px`, one per moved property. */
  changes: string[]
  surfaces: string[]
}

export interface DumpDiff {
  matched: number
  /** Grouped by component file (empty string: unscoped), each list in first-seen order. */
  changed: Map<string, ElementChange[]>
  onlyInOld: StyleDumpRow[]
  onlyInNew: StyleDumpRow[]
}

function describeRow(row: StyleDumpRow): string {
  const tag = /([a-z0-9-]+):nth-of-type\(\d+\)[^>]*$/.exec(row.path)?.[1] ?? '?'
  const classes = row.classes.filter((c) => !c.startsWith('svelte-'))
  return `${tag}${classes.length > 0 ? `.${classes.join('.')}` : ''} "${row.text}"`
}

/**
 * Diffs two dumps by (surface, window, structural key). The same element moving the
 * same way on many surfaces (a settings sidebar on all 25 pages) folds into one
 * change carrying every surface.
 */
export function diffDumps(oldRows: StyleDumpRow[], newRows: StyleDumpRow[]): DumpDiff {
  const oldById = new Map(oldRows.map((row) => [rowId(row), row]))
  const newById = new Map(newRows.map((row) => [rowId(row), row]))
  const changed = new Map<string, ElementChange[]>()
  const folded = new Map<string, ElementChange>()
  let matched = 0
  for (const [id, before] of oldById) {
    const after = newById.get(id)
    if (!after) continue
    matched++
    const changes = DIFFED.filter((p) => before[p] !== after[p]).map((p) => `${p}: ${before[p]} → ${after[p]}`)
    if (changes.length === 0) continue
    const component = after.component || before.component
    const foldKey = `${component}|${rowKey(before)}|${changes.join(';')}`
    const surface = `${before.surface}@${before.window}`
    const existing = folded.get(foldKey)
    if (existing) {
      existing.surfaces.push(surface)
      continue
    }
    const change: ElementChange = { component, element: describeRow(before), changes, surfaces: [surface] }
    folded.set(foldKey, change)
    const list = changed.get(component) ?? []
    list.push(change)
    changed.set(component, list)
  }
  return {
    matched,
    changed,
    onlyInOld: oldRows.filter((row) => !newById.has(rowId(row))),
    onlyInNew: newRows.filter((row) => !oldById.has(rowId(row))),
  }
}

export function formatDiff(diff: DumpDiff): string {
  const lines: string[] = []
  let total = 0
  for (const list of diff.changed.values()) total += list.length
  lines.push(`# Style dump diff`, '')
  lines.push(`- Matched elements: ${String(diff.matched)}`)
  lines.push(`- Changed elements: ${String(total)} in ${String(diff.changed.size)} components`)
  lines.push(`- Only in old: ${String(diff.onlyInOld.length)}; only in new: ${String(diff.onlyInNew.length)}`, '')
  for (const component of [...diff.changed.keys()].sort()) {
    lines.push(`## ${component || '(unscoped)'}`, '')
    for (const change of diff.changed.get(component) ?? []) {
      const where =
        change.surfaces.length === 1
          ? change.surfaces[0]
          : `${change.surfaces[0]} +${String(change.surfaces.length - 1)} more`
      lines.push(`- ${change.element}: ${change.changes.join(', ')} (${where})`)
    }
    lines.push('')
  }
  if (diff.onlyInOld.length + diff.onlyInNew.length > 0) {
    lines.push('## Unmatched elements', '')
    lines.push('A structural key that moved (a wrapper added or removed) shows up here as one of each.', '')
    for (const row of diff.onlyInOld)
      lines.push(`- old only: ${row.surface}@${row.window} ${row.component} ${describeRow(row)}`)
    for (const row of diff.onlyInNew)
      lines.push(`- new only: ${row.surface}@${row.window} ${row.component} ${describeRow(row)}`)
  }
  return lines.join('\n')
}

/** A component's text that computes to the browser's 16px and isn't a title. */
export interface DefaultSizeHit {
  component: string
  element: string
  /** Whether no author rule set `font-size` on it or any ancestor: the browser default proper. */
  inherited: boolean
  surfaces: string[]
}

/**
 * Visible non-title text at 16px. Titles are headings, the dialog title bar, and the
 * element labelling a dialog or region (`isTitle`, set in the page). Folded across
 * surfaces like the diff.
 */
export function defaultSizeHits(rows: StyleDumpRow[]): DefaultSizeHit[] {
  const folded = new Map<string, DefaultSizeHit>()
  for (const row of rows) {
    if (row.fontSize !== '16px' || row.isTitle) continue
    const key = `${row.component}|${rowKey(row)}`
    const surface = `${row.surface}@${row.window}`
    const hit = folded.get(key)
    if (hit) hit.surfaces.push(surface)
    else {
      folded.set(key, {
        component: row.component,
        element: describeRow(row),
        inherited: !row.authorFontSize,
        surfaces: [surface],
      })
    }
  }
  return [...folded.values()]
}

export function formatDefaultSizeReport(hits: DefaultSizeHit[], rows: StyleDumpRow[]): string {
  const surfaces = new Set(rows.map((row) => `${row.surface}@${row.window}`))
  const byComponent = new Map<string, DefaultSizeHit[]>()
  for (const hit of hits) byComponent.set(hit.component, [...(byComponent.get(hit.component) ?? []), hit])
  const ranked = [...byComponent.entries()].sort((a, b) => b[1].length - a[1].length || (a[0] < b[0] ? -1 : 1))
  const lines = [
    '# Text at the browser default (16px), not a title',
    '',
    `- Rows: ${String(rows.length)} from ${String(surfaces.size)} surface sightings`,
    `- Distinct elements at 16px: ${String(hits.length)} (${String(hits.filter((h) => h.inherited).length)} with no author font-size anywhere above them)`,
    `- Components: ${String(byComponent.size)}`,
    '',
  ]
  for (const [component, list] of ranked) {
    lines.push(`## ${component || '(unscoped)'} (${String(list.length)})`, '')
    for (const hit of list) {
      const where =
        hit.surfaces.length === 1 ? hit.surfaces[0] : `${hit.surfaces[0]} +${String(hit.surfaces.length - 1)} more`
      lines.push(`- ${hit.element}${hit.inherited ? ' (browser default)' : ''} (${where})`)
    }
    lines.push('')
  }
  return lines.join('\n')
}

/** What the codemod is asked to delete in one file: the redundancy report's address fields. */
export interface DeletionTarget {
  start: number
  end: number
  property: string
  value: string
  selector: string
  line: number
}

export interface DeletionResult {
  output: string
  removed: number
  /** Targets not found at their recorded offsets: the file changed since the sweep. */
  missing: DeletionTarget[]
  /** Rules removed whole because the deletion left them empty. */
  emptiedRules: string[]
  /** Deletions with a comment right above them, which may now describe nothing. */
  commentWarnings: string[]
}

interface Range {
  start: number
  end: number
}

/** Widens `[start, end)` to whole lines when nothing else shares them. */
function widenToLines(source: string, range: Range): Range {
  let lineStart = range.start
  while (lineStart > 0 && (source[lineStart - 1] === ' ' || source[lineStart - 1] === '\t')) lineStart--
  let lineEnd = range.end
  while (lineEnd < source.length && (source[lineEnd] === ' ' || source[lineEnd] === '\t')) lineEnd++
  const ownsStart = lineStart === 0 || source[lineStart - 1] === '\n'
  const ownsEnd = lineEnd === source.length || source[lineEnd] === '\n'
  if (ownsStart && ownsEnd) return { start: lineStart, end: Math.min(source.length, lineEnd + 1) }
  return { start: range.start, end: lineEnd }
}

/** True when the line above `offset` ends a comment. */
function commentAbove(source: string, offset: number): boolean {
  const lineStart = source.lastIndexOf('\n', offset - 1) + 1
  const above = source.slice(0, Math.max(0, lineStart - 1))
  return /\*\/\s*$/.test(above.slice(above.lastIndexOf('\n') + 1))
}

/** A whole rule's lines; between two blank lines, one of them too, so no double gap is left. */
function wholeRuleRange(source: string, rule: { start: number; end: number }): Range {
  const whole = widenToLines(source, rule)
  const blankBefore = whole.start >= 2 && source[whole.start - 1] === '\n' && source[whole.start - 2] === '\n'
  if (blankBefore && source[whole.end] === '\n') whole.end++
  return whole
}

/** A declaration through its own `;` (the last in a block may have none), on its own line if alone there. */
function declarationRange(source: string, decl: SourceDeclaration): Range {
  let end = decl.end
  while (end < source.length && /\s/.test(source[end]) && source[end] !== '\n') end++
  if (source[end] === ';') end++
  else end = decl.end
  return widenToLines(source, { start: decl.start, end })
}

/**
 * Deletes exactly the listed declarations, found by re-parsing the file with Svelte's
 * CSS parser and matching offset AND property AND value, so a file that moved since
 * the sweep is refused declaration by declaration rather than edited at a stale
 * offset. A rule left with no declarations and no nested rules goes as a whole.
 */
export function deleteDeclarations(file: string, source: string, targets: DeletionTarget[]): DeletionResult {
  const decls = indexSourceDeclarations(file, source)
  const missing: DeletionTarget[] = []
  const found: SourceDeclaration[] = []
  for (const target of targets) {
    const decl = decls.find(
      (d) => d.start === target.start && d.property === target.property && d.value === target.value,
    )
    if (decl) found.push(decl)
    else missing.push(target)
  }
  const byRule = new Map<number, SourceDeclaration[]>()
  for (const decl of found) byRule.set(decl.rule.start, [...(byRule.get(decl.rule.start) ?? []), decl])

  const ranges: Range[] = []
  const emptiedRules: string[] = []
  const commentWarnings: string[] = []
  for (const list of byRule.values()) {
    const first = list[0]
    if (list.length === first.rule.childCount) {
      ranges.push(wholeRuleRange(source, first.rule))
      emptiedRules.push(`${file}:${String(first.line)} ${first.selector}`)
      if (commentAbove(source, first.rule.start)) {
        commentWarnings.push(`${file}: comment above the removed rule \`${first.selector}\``)
      }
      continue
    }
    for (const decl of list) {
      ranges.push(declarationRange(source, decl))
      if (commentAbove(source, decl.start)) {
        commentWarnings.push(`${file}:${String(decl.line)}: comment above \`${decl.selector} { ${decl.property} }\``)
      }
    }
  }
  ranges.sort((a, b) => b.start - a.start)
  let output = source
  for (const range of ranges) output = output.slice(0, range.start) + output.slice(range.end)
  // A component whose every rule went loses its `<style>` block too: stylelint refuses an empty one.
  if (file.endsWith('.svelte')) output = output.replace(/\n*<style>\s*<\/style>\n?/, '\n')
  return { output, removed: found.length, missing, emptiedRules, commentWarnings }
}
