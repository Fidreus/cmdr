/**
 * The plural reader for RAW catalog values (`getMessage()`, the `errors.*` family):
 * a `{<name>, plural, one {…} few {…} other {…}}` block, with ICU's own syntax, in
 * text that otherwise never meets the ICU engine. The block's branch is picked with
 * `Intl.PluralRules` for the catalog locale (the same engine `t()`'s plurals use),
 * and `#` in it becomes the locale-formatted number. Everything else stays raw: the
 * caller's `{token}` replacements, `esc()` entities, and single apostrophes.
 *
 * One kind of block beyond the platform one, and never nested in itself. A platform
 * block resolves first (`platform-select.ts`), so a plural may sit inside a branch.
 * Mechanism: `DETAILS.md` § Raw plurals.
 *
 * Dependency-free and ES2020 on purpose, like `platform-select.ts`: the i18n checks
 * import it by relative path, outside Vite's aliases.
 */

import { matchingBrace } from './platform-select.ts'

/** The CLDR categories a branch may name, in the order a block spells them. */
export const RAW_PLURAL_CATEGORIES: readonly Intl.LDMLPluralRule[] = Object.freeze([
  'zero',
  'one',
  'two',
  'few',
  'many',
  'other',
])

/** A block opens with exactly `{<name>, plural, `: the canonical ICU spelling, so a prefix scan is sound. */
const OPENER = /\{([a-zA-Z][a-zA-Z0-9]*), plural, /g
const HAS_OPENER = /\{[a-zA-Z][a-zA-Z0-9]*, plural, /

/** An exact-number selector (`=0`, `=1`), which wins over the category for that number. */
const EXACT = /^=\d+$/

/** One branch of a block: its selector (`one`, `=0`) and its raw body. */
export interface RawPluralBranch {
  selector: string
  body: string
}

/** A run of a raw value: plain text, or a plural block over `arg`. */
export type RawPluralPart =
  | { kind: 'text'; text: string }
  | { kind: 'plural'; arg: string; branches: readonly RawPluralBranch[] }

/** Whether `value` carries a plural block at all (a cheap test before parsing). */
export function hasRawPlural(value: string): boolean {
  return HAS_OPENER.test(value)
}

function skipSpaces(value: string, from: number): number {
  let i = from
  while (i < value.length && /\s/.test(value[i])) i += 1
  return i
}

/**
 * The branches of the block whose opener starts at `open`, and the index just past
 * its closing `}`, or `null` for a malformed block: unbalanced braces, an unknown or
 * repeated selector, no `other`, or a plural nested in a branch.
 */
function parseBlockAt(
  value: string,
  open: number,
  prefixLength: number,
): { branches: RawPluralBranch[]; end: number } | null {
  const close = matchingBrace(value, open)
  if (close === -1) return null
  const branches: RawPluralBranch[] = []
  let i = open + prefixLength
  for (;;) {
    i = skipSpaces(value, i)
    if (i === close) break
    const selector = /^(=\d+|[a-z]+)/.exec(value.slice(i, close))?.[0]
    if (selector === undefined) return null
    const known = EXACT.test(selector) || (RAW_PLURAL_CATEGORIES as readonly string[]).includes(selector)
    if (!known || branches.some((branch) => branch.selector === selector)) return null
    i = skipSpaces(value, i + selector.length)
    if (value[i] !== '{') return null
    const bodyClose = matchingBrace(value, i)
    if (bodyClose === -1 || bodyClose > close) return null
    const body = value.slice(i + 1, bodyClose)
    if (hasRawPlural(body)) return null
    branches.push({ selector, body })
    i = bodyClose + 1
  }
  if (!branches.some((branch) => branch.selector === 'other')) return null
  return { branches, end: close + 1 }
}

/**
 * `value` split into text runs and plural blocks, in order, or `null` when any block
 * in it is malformed. A value with no block is one text run.
 */
export function parseRawPlurals(value: string): RawPluralPart[] | null {
  const parts: RawPluralPart[] = []
  let from = 0
  OPENER.lastIndex = 0
  let match: RegExpExecArray | null
  while ((match = OPENER.exec(value)) !== null) {
    const parsed = parseBlockAt(value, match.index, match[0].length)
    if (parsed === null) return null
    if (match.index > from) parts.push({ kind: 'text', text: value.slice(from, match.index) })
    parts.push({ kind: 'plural', arg: match[1], branches: parsed.branches })
    from = parsed.end
    OPENER.lastIndex = parsed.end
  }
  if (from < value.length || parts.length === 0) parts.push({ kind: 'text', text: value.slice(from) })
  return parts
}

/** The inverse of {@link parseRawPlurals}: the parts written back as one value, each block in canonical spelling. */
export function formatRawPlurals(parts: readonly RawPluralPart[]): string {
  return parts
    .map((part) =>
      part.kind === 'text'
        ? part.text
        : `{${part.arg}, plural, ${part.branches.map(({ selector, body }) => `${selector} {${body}}`).join(' ')}}`,
    )
    .join('')
}

/** What resolving needs from the locale: its plural rules and its number format. */
export interface RawPluralLocale {
  select: (n: number) => Intl.LDMLPluralRule
  format: (n: number) => string
}

/**
 * The branch body `n` reads: an exact `=n` branch first, then its CLDR category,
 * then `other`.
 */
function pickBranch(branches: readonly RawPluralBranch[], n: number, locale: RawPluralLocale): string {
  const exact = branches.find((branch) => branch.selector === `=${String(n)}`)
  if (exact !== undefined) return exact.body
  const category = locale.select(n)
  const branch = branches.find((candidate) => candidate.selector === category)
  return (branch ?? branches.find((candidate) => candidate.selector === 'other'))?.body ?? ''
}

/**
 * `value` with each plural block replaced by the branch its count reads, `#` in it
 * written as the locale's number. A block whose count is missing reads `other` with
 * its `#` left as is (a caller bug the call-site tests catch, never a crash), and a
 * malformed value comes back unchanged (the catalog check fails it first).
 * @param value a raw catalog value, already cut down to this system's platform branch
 * @param counts the raw number behind each block's `{name}`
 * @param locale the catalog locale's plural rules and number format
 */
export function resolveRawPlurals(
  value: string,
  counts: Readonly<Record<string, number>> | undefined,
  locale: RawPluralLocale,
): string {
  if (!hasRawPlural(value)) return value
  const parts = parseRawPlurals(value)
  if (parts === null) return value
  return parts
    .map((part) => {
      if (part.kind === 'text') return part.text
      const n = counts?.[part.arg]
      if (n === undefined) return part.branches.find((branch) => branch.selector === 'other')?.body ?? ''
      return pickBranch(part.branches, n, locale).replaceAll('#', () => locale.format(n))
    })
    .join('')
}

/** Plural rules per catalog tag: costly to build, and the tag set is tiny. */
const pluralRulesCache = new Map<string, Intl.PluralRules>()

/**
 * The {@link RawPluralLocale} for a resolved catalog tag: its memoized `Intl.PluralRules`, and `format` for `#`.
 * @param tag the RESOLVED catalog tag (the one `t()`'s engine is built with)
 * @param format the integer format every other count on screen uses
 */
export function rawPluralLocaleFor(tag: string, format: (n: number) => string): RawPluralLocale {
  let rules = pluralRulesCache.get(tag)
  if (rules === undefined) {
    rules = new Intl.PluralRules(tag)
    pluralRulesCache.set(tag, rules)
  }
  const resolved = rules
  return { select: (n) => resolved.select(n), format }
}
