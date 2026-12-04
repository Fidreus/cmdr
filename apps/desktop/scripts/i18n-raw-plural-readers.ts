/**
 * How the i18n tooling reads a RAW value's `{name, plural, …}` blocks (`src/lib/intl/raw-plural.ts`, the runtime's own
 * parser): the texts and renderings a word or token check reads, each block's categories, and the raw family's
 * "still English under other categories" test. Pure, and dependent on nothing but the runtime parser and the platform
 * splitter, so `i18n-catalog-lib.ts` (which re-exports all of it) builds on top. Mechanism:
 * `src/lib/intl/DETAILS.md` § Raw plurals.
 */

import { parseRawPlurals, type RawPluralPart } from '../src/lib/intl/raw-plural.ts'
import { platformBranches } from './i18n-platform-branches.ts'

/**
 * A raw text's parts (`raw-plural.ts`): its text runs and `{name, plural, …}` blocks, or one text run for a value with
 * none or a malformed one (the ICU check reports that). Read one platform branch at a time.
 */
function rawPartsOf(text: string): RawPluralPart[] {
  return parseRawPlurals(text) ?? [{ kind: 'text', text }]
}

/**
 * The texts a raw value can show, plural block by plural branch: each text run and each branch body (`#` kept), in
 * order, for a reader that judges words or `{token}`s. A value with no block is itself. Read one platform branch at a
 * time.
 * @param text a raw value, or one of its platform branches
 */
export function rawPluralTexts(text: string): string[] {
  return rawPartsOf(text).flatMap((part) => (part.kind === 'text' ? [part.text] : part.branches.map((b) => b.body)))
}

/**
 * Every way a raw text can read, one rendering per combination of its plural branches, each `#` written as the block's
 * `{name}` (a number insert, like any other `{token}`). For a reader that judges whole sentences (typography, term
 * matching). A value with no block is itself. Read one platform branch at a time.
 * @param text a raw value, or one of its platform branches
 */
export function rawPluralRenderings(text: string): string[] {
  let renderings = ['']
  for (const part of rawPartsOf(text)) {
    const options =
      part.kind === 'text' ? [part.text] : part.branches.map(({ body }) => body.replaceAll('#', `{${part.arg}}`))
    renderings = renderings.flatMap((head) => [...new Set(options)].map((option) => head + option))
  }
  return [...new Set(renderings)]
}

/**
 * The keyword plural categories (`one`, `few`, `other`; never an exact `=N`) each raw plural block names, by its
 * count's name: the raw family's `pluralCategories`, for the plural-coverage and parity checks.
 * @param text a raw value, or one of its platform branches (each branch of a block is read in turn)
 */
export function rawPluralCategories(text: string): Map<string, Set<string>> {
  const categories = new Map<string, Set<string>>()
  for (const { text: branch } of platformBranches(text)) {
    for (const part of rawPartsOf(branch)) {
      if (part.kind !== 'plural') continue
      const set = categories.get(part.arg) ?? new Set<string>()
      for (const { selector } of part.branches) if (!selector.startsWith('=')) set.add(selector)
      categories.set(part.arg, set)
    }
  }
  return categories
}

/**
 * `showsOnlySourceText` for the raw family: whether a locale's raw value shows nothing but its source's words, though
 * its plural blocks branch on other categories (a Russian `many` pasted from English `other`). Same text runs, and
 * every locale branch body one the source has.
 * @param sourceValue the source (usually English) raw text
 * @param localeValue the locale's raw text
 */
export function rawShowsOnlySourceText(sourceValue: string, localeValue: string): boolean {
  if (sourceValue === localeValue) return true
  const source = parseRawPlurals(sourceValue)
  const locale = parseRawPlurals(localeValue)
  if (source === null || locale === null || source.length !== locale.length) return false
  return source.every((part, i) => {
    const other = locale[i]
    if (part.kind === 'text') return other.kind === 'text' && other.text === part.text
    if (other.kind !== 'plural' || other.arg !== part.arg) return false
    const bodies = new Set(part.branches.map((branch) => branch.body))
    return other.branches.every((branch) => bodies.has(branch.body))
  })
}
