/**
 * DON'T-TRANSLATE TOKENS check (i18n maintenance): WARN class.
 *
 * Some tokens must survive translation verbatim: brand and product names, and the
 * system-label substitution tokens. If an English value contains one and the
 * locale's value dropped it, the translator likely localized something that
 * shouldn't be. That's a quality slip, not a crash, so warn-only.
 *
 * The curated lists (`BRAND_WORDS`, `SYSTEM_TOKENS`) live in `i18n-catalog-lib.ts`
 * as the single source of truth, shared with the pseudolocale generator (which
 * keeps them verbatim so en-XA passes this check). Two token kinds (NO
 * language-specific translations, only token NAMES):
 *  1. Brand/system WORDS: literal substrings that must appear verbatim. Derived
 *     from the brand glossary (`brand/copy/cmdr-copy.md`, `docs/guides/branding.md`)
 *     and the product's external entities. Matched whole-word, case-sensitively
 *     (so "macOS" must stay "macOS"). A locale legitimately omitting one (a
 *     reworded sentence) produces a soft warn for a human to confirm.
 *  2. Substitution TOKENS: `{system_settings}` and friends, the
 *     `expandSystemStrings` placeholders the raw error pipeline replaces by name
 *     (mirrors `src/lib/system-strings.svelte.ts` `ENGLISH_DEFAULTS`). These are
 *     ALSO guarded structurally by the parity check (raw `{token}` parity); listing
 *     them here adds a clearer, token-specific message for the common case.
 *
 * Settings search keyword lists (`isSearchKeywordsKey`) are exempt: they add
 * synonyms, and brands live in the row's language-neutral `terms`.
 *
 * An actor-only "Cmdr" (`@key.brandActorOnly: true` on the `en` key) may drop:
 * where English names Cmdr only as the one doing or failing an action ("Cmdr
 * couldn’t open X"), a language whose natural form is impersonal ("X couldn’t be
 * opened") loses nothing by leaving it out. The field frees "Cmdr" alone, never
 * another brand, and only on the key that carries it; a malformed one (not
 * `true`, or on a key whose English has no "Cmdr") fails the check, so a stale
 * flag can't linger. Rule: `docs/guides/i18n-translation.md` § Term-choice
 * principles.
 *
 * Warn-only by design: a judgment-call quality signal, so it never blocks a build.
 *
 * Library module invoked by `i18n-check-catalogs.ts` and `i18n-check-locale.ts`.
 */

import {
  BASE_LOCALE,
  BRAND_WORDS,
  SYSTEM_TOKENS,
  hasWholeWord,
  hasBrandPresent,
  isSearchKeywordsKey,
  judgedBranchPairs,
  loadCatalog,
} from './i18n-catalog-lib.ts'
import type { Catalog } from './i18n-catalog-lib.ts'
import { EXIT_ERROR, runLocaleCheck } from './i18n-locale-check-lib.ts'
import type { LocaleCheckOptions } from './i18n-locale-check-lib.ts'

export { BRAND_WORDS, SYSTEM_TOKENS }

/** The one brand an `en` key's `brandActorOnly` lets a translation drop. */
const ACTOR_BRAND = 'Cmdr'

/**
 * The `en` keys whose "Cmdr" is only the sentence's actor (`@key.brandActorOnly: true`),
 * plus one line per malformed flag: a value other than `true`, or a key whose
 * English doesn't carry "Cmdr" (so the flag would excuse nothing).
 * @param base the `en` catalog
 */
export function actorOnlyKeys(base: Catalog): { keys: Set<string>; problems: string[] } {
  const keys = new Set<string>()
  const problems: string[] = []
  for (const [key, meta] of Object.entries(base.metadata)) {
    if (!('brandActorOnly' in meta)) continue
    const english = base.messages[key] as string | undefined
    if (meta.brandActorOnly !== true) {
      problems.push(`@${key}.brandActorOnly must be true (or absent)`)
    } else if (english === undefined || !hasWholeWord(english, ACTOR_BRAND)) {
      problems.push(`@${key}.brandActorOnly is set, but the English has no "${ACTOR_BRAND}" to drop; remove it`)
    } else {
      keys.add(key)
    }
  }
  return { keys, problems }
}

/**
 * Lists the don't-translate tokens that English carries for a key but the locale's
 * value dropped. For brand words the two sides use DIFFERENT presence tests on
 * purpose: STRICT whole-word on the English side (does en carry the bare brand?),
 * but suffix-aware `hasBrandPresent` on the locale side (does the locale still carry
 * it, possibly inflected — "Cmdrben", "Cmdrs"?). So a genuine omission is still
 * flagged, but a brand that took a natural inflectional suffix is not a false drop.
 * System tokens are literal substrings on both sides. A platform block is judged
 * branch by branch (`judgedBranchPairs`): a token is expected only where the
 * English same branch has it, a branch still carrying its English is skipped, and
 * a drop names its branch. Exposed for unit tests.
 * @param englishValue the English value
 * @param localeValue the locale's value
 * @param opts.actorOnly the key's "Cmdr" is only the actor (`@key.brandActorOnly`), so dropping it is fine
 * @returns dropped tokens, in branch order, each branch's sorted and deduped
 */
export function droppedTokens(englishValue: string, localeValue: string, opts: { actorOnly?: boolean } = {}): string[] {
  const actorOnly = opts.actorOnly ?? false
  return judgedBranchPairs(englishValue, localeValue).flatMap(({ name, source, locale }) =>
    droppedFromText(source, locale, actorOnly).map((token) => (name === null ? token : `${token} (${name} branch)`)),
  )
}

/** `droppedTokens` for one plain pair of texts. */
function droppedFromText(englishValue: string, localeValue: string, actorOnly: boolean): string[] {
  const dropped: string[] = []
  for (const word of BRAND_WORDS) {
    if (actorOnly && word === ACTOR_BRAND) continue
    // Casings listed together (`git` / `Git`) are one brand: German capitalizes the noun, and that keeps it.
    const casings = BRAND_WORDS.filter((other) => other.toLowerCase() === word.toLowerCase())
    if (hasWholeWord(englishValue, word) && !casings.some((casing) => hasBrandPresent(localeValue, casing))) {
      dropped.push(word)
    }
  }
  for (const token of SYSTEM_TOKENS) {
    if (englishValue.includes(token) && !localeValue.includes(token)) dropped.push(token)
  }
  return dropped.sort()
}

/**
 * Runs the don't-translate check over the catalogs under `messagesRoot`.
 * @param opts.messagesRoot override the `messages/` root (for tests)
 * @param opts.write output sink, one line at a time (for tests)
 */
export function runDontTranslateCheck(opts: LocaleCheckOptions = {}): number {
  const write =
    opts.write ??
    ((line: string) => {
      console.log(line)
    })
  // A fact about the English key, so it's read from `en` itself: an overlay's layered source would let its base
  // locale's `@key` blocks replace `en`'s.
  const { keys: actorOnly, problems } = actorOnlyKeys(loadCatalog(BASE_LOCALE, opts.messagesRoot))
  if (problems.length > 0) {
    write(`Malformed @key.brandActorOnly in ${BASE_LOCALE}:`)
    for (const problem of problems) write(`  - ${problem}`)
    return EXIT_ERROR
  }
  return runLocaleCheck({
    title: "Don't-translate tokens",
    messagesRoot: opts.messagesRoot,
    write: opts.write,
    only: opts.only,
    summaryLine: (count) => `${String(count)} key(s) dropped a brand/system token that must stay verbatim:`,
    inspectLocale: ({ source, catalog, findings }) => {
      for (const [key, localeValue] of Object.entries(catalog.messages)) {
        const englishValue = source.messages[key]
        // A locale key with no counterpart in the catalog it overrides can't drop one of its tokens; skip it.
        // The record index is `string` to the types, but undefined at runtime when the key is absent.
        // eslint-disable-next-line @typescript-eslint/no-unnecessary-condition
        if (englishValue === undefined) continue
        // A keyword list adds synonyms; the row's language-neutral `terms` already carry its brands.
        if (isSearchKeywordsKey(key)) continue
        const dropped = droppedTokens(englishValue, localeValue, { actorOnly: actorOnly.has(key) })
        if (dropped.length > 0) findings.add(key, `dropped ${dropped.join(', ')} (keep verbatim)`)
      }
    },
  })
}
