/**
 * The Node half of the style dump: from what the running app shows back to the
 * source that wrote it.
 *
 * - **Component files.** A scoped element carries `svelte-<hash>`, and with no
 *   `cssHash` option Svelte hashes the component's FILENAME, relative to the Vite root
 *   (`apps/desktop`), not its CSS. `svelteHashFor` asks the compiler itself for that
 *   hash (a one-rule component compiled under the file's path), so a change to
 *   Svelte's default shows up as unmapped hashes rather than as wrong answers.
 * - **Declarations.** Every `<style>` block and `.css` file under `src/` is parsed
 *   with Svelte's own CSS parser (the one that compiles them), giving each
 *   `font-size` / `font-weight` / `color` declaration its exact offsets.
 * - **Matching.** A live CSSOM rule is minified and scoped; its selector is brought
 *   back to source shape by dropping the `.svelte-<hash>` classes, and the source
 *   side by unwrapping `:global(...)`, then both go through css-tree's generator so
 *   whitespace and quoting can't make them differ.
 *
 * `DETAILS.md` § "The style dump" has the full picture.
 */

import { readdirSync, readFileSync } from 'node:fs'
import { join, relative, sep } from 'node:path'
import { compile, parse } from 'svelte/compiler'
import * as csstree from 'css-tree'

export const TYPE_PROPERTIES = ['font-size', 'font-weight', 'color'] as const
export type TypeProperty = (typeof TYPE_PROPERTIES)[number]

/** One source declaration of a property the style dump cares about. */
export interface SourceDeclaration {
  /** Path relative to `apps/desktop`, `/`-separated. */
  file: string
  property: TypeProperty
  value: string
  important: boolean
  /** Offsets into the whole file: `source.slice(start, end)` is `prop: value[ !important]`, no `;`. */
  start: number
  end: number
  /** 1-based. */
  line: number
  column: number
  /** The rule's selector exactly as written (nesting resolved, so the full selector). */
  selector: string
  /** One canonical form per comma-separated selector, for matching against the CSSOM. */
  canonicalParts: string[]
  /** Canonical enclosing at-rules, outermost first, `|`-joined; empty at top level. */
  media: string
  /**
   * The value of a `font` shorthand in the same rule, if any. Deleting `font-size`
   * there falls back to the shorthand's size, which the live test (which removes the
   * merged longhand) can't see, so only `font: inherit` is safe.
   */
  fontShorthand: string | null
  /** The enclosing rule, in file offsets (`start` = its prelude, `end` = past its `}`). */
  rule: { start: number; end: number; childCount: number }
}

/** Lists `.svelte` and `.css` files under `src/`, relative to `desktopDir`. */
export function listStyleSources(desktopDir: string): string[] {
  const out: string[] = []
  const walk = (dir: string): void => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = join(dir, entry.name)
      if (entry.isDirectory()) walk(full)
      else if (entry.name.endsWith('.svelte') || entry.name.endsWith('.css')) {
        out.push(relative(desktopDir, full).split(sep).join('/'))
      }
    }
  }
  walk(join(desktopDir, 'src'))
  return out.sort()
}

/** The `svelte-<hash>` class Svelte gives the component at `relPath` (relative to `apps/desktop`). */
export function svelteHashFor(relPath: string): string {
  const result = compile('<p class="x"></p><style>.x { color: red; }</style>', { filename: relPath, css: 'external' })
  const match = /svelte-[a-z0-9]+/.exec(result.css?.code ?? '')
  if (!match) throw new Error(`svelte compiled no scoped class for ${relPath}`)
  return match[0]
}

/** `svelte-<hash>` → component file, for every component under `src/`. */
export function buildHashIndex(files: string[]): Map<string, string> {
  const index = new Map<string, string>()
  for (const file of files) if (file.endsWith('.svelte')) index.set(svelteHashFor(file), file)
  return index
}

/** Removes `:global(...)` wrappers (keeping their contents) and bare `:global` tokens. */
export function stripGlobal(selector: string): string {
  let out = ''
  let i = 0
  while (i < selector.length) {
    if (selector.startsWith(':global(', i)) {
      let depth = 1
      let j = i + ':global('.length
      const innerStart = j
      while (j < selector.length && depth > 0) {
        if (selector[j] === '(') depth++
        else if (selector[j] === ')') depth--
        j++
      }
      out += stripGlobal(selector.slice(innerStart, j - 1))
      i = j
    } else if (selector.startsWith(':global', i) && !/[\w-]/.test(selector[i + ':global'.length] ?? '')) {
      i += ':global'.length
    } else {
      out += selector[i]
      i++
    }
  }
  return out
}

/** Splits a selector list at top-level commas. */
export function splitSelectorList(text: string): string[] {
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
  return parts.filter((p) => p !== '')
}

/**
 * One selector (no top-level commas) in a form both sides agree on: no Svelte scoping
 * classes, no `:global`, whitespace and quoting normalized by css-tree.
 */
export function canonicalSelector(selector: string): string {
  const unscoped = stripGlobal(selector)
    .replace(/:where\(\.svelte-[a-z0-9]+\)/g, '')
    .replace(/\.svelte-[a-z0-9]+/g, '')
    .replace(/\s+/g, ' ')
    .trim()
  let generated = unscoped
  try {
    generated = csstree.generate(csstree.parse(unscoped, { context: 'selector' }))
  } catch {
    // Keep the whitespace-collapsed text; a selector css-tree can't read still compares.
  }
  return generated.replace(/["']/g, '').replace(/::(before|after)\b/g, ':$1')
}

/** An at-rule prelude in canonical form: `@media (max-width: 600px)` → `@media(max-width:600px)`. */
export function canonicalAtRule(text: string): string {
  return text.toLowerCase().replace(/\s+/g, '')
}

/** The svelte-hash of a CSSOM selector part, or empty for a global one. */
export function hashOfSelector(selector: string): string {
  return /\.svelte-([a-z0-9]+)/.exec(selector)?.[0].slice(1) ?? ''
}

// Svelte's modern CSS AST, the parts this module reads.
interface CssNode {
  type: string
  start: number
  end: number
}
interface CssDeclaration extends CssNode {
  type: 'Declaration'
  property: string
  value: string
}
interface CssRule extends CssNode {
  type: 'Rule'
  prelude: CssNode
  block: { children: CssChild[] }
}
interface CssAtrule extends CssNode {
  type: 'Atrule'
  name: string
  prelude: string
  block: { children: CssChild[] } | null
}
type CssChild = CssDeclaration | CssRule | CssAtrule

/** Where a file's CSS sits: the parsed children plus the offset to add to reach file offsets. */
function parseStyle(file: string, source: string): { children: CssChild[]; offset: number } | null {
  // A `.css` file goes through the same parser, wrapped as a style block.
  const wrapped = file.endsWith('.css')
  const text = wrapped ? `<style>${source}</style>` : source
  const ast = parse(text, { modern: true }) as unknown as { css: { children: CssChild[] } | null }
  if (!ast.css) return null
  return { children: ast.css.children, offset: wrapped ? -'<style>'.length : 0 }
}

/** Resolves a nested selector list against its parent's (CSS nesting). */
function resolveNesting(parents: string[], child: string): string[] {
  const childParts = splitSelectorList(child)
  if (parents.length === 0) return childParts
  const out: string[] = []
  for (const parent of parents) {
    for (const part of childParts) out.push(part.includes('&') ? part.split('&').join(parent) : `${parent} ${part}`)
  }
  return out
}

function lineColumn(source: string, offset: number): { line: number; column: number } {
  let line = 1
  let lineStart = 0
  for (let i = 0; i < offset; i++) {
    if (source.charCodeAt(i) === 10) {
      line++
      lineStart = i + 1
    }
  }
  return { line, column: offset - lineStart + 1 }
}

/** Every `font-size` / `font-weight` / `color` declaration in one file. */
export function indexSourceDeclarations(file: string, source: string): SourceDeclaration[] {
  const parsed = parseStyle(file, source)
  if (!parsed) return []
  const text = file.endsWith('.css') ? `<style>${source}</style>` : source
  const out: SourceDeclaration[] = []
  const visit = (children: CssChild[], parents: string[], media: string[]): void => {
    for (const node of children) {
      if (node.type === 'Rule') {
        const written = text.slice(node.prelude.start, node.prelude.end).trim()
        const selectors = resolveNesting(parents, written)
        const font = node.block.children.find((c) => c.type === 'Declaration' && c.property.toLowerCase() === 'font')
        const fontShorthand = font?.type === 'Declaration' ? font.value.trim() : null
        for (const child of node.block.children) {
          if (child.type !== 'Declaration') continue
          const property = child.property.toLowerCase()
          if (!(TYPE_PROPERTIES as readonly string[]).includes(property)) continue
          const start = child.start + parsed.offset
          const end = child.end + parsed.offset
          const important = /!\s*important\s*$/i.test(child.value)
          out.push({
            file,
            property: property as TypeProperty,
            value: child.value.replace(/\s*!\s*important\s*$/i, '').trim(),
            important,
            start,
            end,
            ...lineColumn(source, start),
            selector: selectors.join(', '),
            canonicalParts: selectors.map(canonicalSelector),
            media: media.join('|'),
            fontShorthand,
            rule: {
              start: node.start + parsed.offset,
              end: node.end + parsed.offset,
              childCount: node.block.children.length,
            },
          })
        }
        visit(
          node.block.children.filter((c) => c.type !== 'Declaration'),
          selectors,
          media,
        )
      } else if (node.type === 'Atrule' && node.block) {
        visit(node.block.children, parents, media.concat(canonicalAtRule(`@${node.name}${node.prelude}`)))
      }
    }
  }
  visit(parsed.children, [], [])
  return out
}

/** All source declarations plus the hash → component map, built once per run. */
export interface SourceIndex {
  hashToFile: Map<string, string>
  /** Per component file, its declarations. */
  byFile: Map<string, SourceDeclaration[]>
  /** Declarations that can match an unscoped CSSOM rule: every `.css` file's, plus `:global` ones. */
  globals: SourceDeclaration[]
  /** Files Svelte's parser refused, with the reason. */
  unparsed: string[]
}

export function buildSourceIndex(desktopDir: string): SourceIndex {
  const files = listStyleSources(desktopDir)
  const byFile = new Map<string, SourceDeclaration[]>()
  const globals: SourceDeclaration[] = []
  const unparsed: string[] = []
  for (const file of files) {
    try {
      const decls = indexSourceDeclarations(file, readFileSync(join(desktopDir, file), 'utf8'))
      byFile.set(file, decls)
      for (const decl of decls) if (file.endsWith('.css') || decl.selector.includes(':global')) globals.push(decl)
    } catch (err) {
      unparsed.push(`${file}: ${err instanceof Error ? err.message : String(err)}`)
    }
  }
  return { hashToFile: buildHashIndex(files), byFile, globals, unparsed }
}

/** Where one selector of a live rule's declaration came from, or why that's unknown. */
export interface PartMapping {
  /** The CSSOM selector part. */
  part: string
  status: 'mapped' | 'ambiguous' | 'unmapped'
  decl?: SourceDeclaration
  /** How many source declarations tied, when `ambiguous` (the last one is `decl`). */
  candidates?: number
}

/**
 * Maps one selector part of a live declaration back to its source declaration. Media
 * must match too; among several exact matches, the LAST in source order wins (it's
 * the one the cascade, and the minifier, kept).
 */
export function mapPart(
  index: SourceIndex,
  part: string,
  property: TypeProperty,
  mediaLabels: string[],
  value: string,
): PartMapping {
  const hash = hashOfSelector(part)
  const file = hash === '' ? undefined : index.hashToFile.get(hash)
  if (hash !== '' && file === undefined) return { part, status: 'unmapped' }
  const pool = file === undefined ? index.globals : (index.byFile.get(file) ?? [])
  const canonical = canonicalSelector(part)
  const media = mediaLabels.map(canonicalAtRule).join('|')
  const exact = pool.filter((d) => d.property === property && d.media === media && d.canonicalParts.includes(canonical))
  if (exact.length === 1) return { part, status: 'mapped', decl: exact[0] }
  if (exact.length > 1) {
    const sameValue = exact.filter((d) => normalizeValue(d.value) === normalizeValue(value))
    if (sameValue.length === 1) return { part, status: 'mapped', decl: sameValue[0] }
    const pick = (sameValue.length > 0 ? sameValue : exact).at(-1)
    return { part, status: 'ambiguous', decl: pick, candidates: exact.length }
  }
  // The minifier folds a source selector list sharing a block into one `:is(a, b)`.
  // Each inner selector must lead to the SAME source declaration to count.
  const folded = /^:is\((.*)\)$/.exec(part)
  if (folded) {
    const inner = splitSelectorList(folded[1]).map((p) => mapPart(index, p, property, mediaLabels, value))
    const first = inner.at(0)
    if (
      first !== undefined &&
      first.status === 'mapped' &&
      inner.every((m) => m.status === 'mapped' && m.decl === first.decl)
    ) {
      return { part, status: 'mapped', decl: first.decl }
    }
  }
  return { part, status: 'unmapped' }
}

function normalizeValue(value: string): string {
  return value.toLowerCase().replace(/\s+/g, '')
}
