/**
 * ICU VALIDITY check (i18n maintenance): ERROR class.
 *
 * Every NON-`en` ICU message must compile via `intl-messageformat` (the exact
 * engine the runtime uses). A stray unescaped `'`/`{`/`<`, an unclosed tag, or a
 * malformed `plural`/`select` THROWS at render time, so an invalid locale message
 * is a runtime crash, not a typo, so this FAILS the build (Go wrapper maps exit
 * 1 → ERROR).
 *
 * The RAW families (`isRawKey`: `errors.*` plus the native `menu.*` /
 * `licensing.windowTitle.*` / `main.instanceLock.*` that Rust draws) are not
 * parsed as ICU. They resolve through `getMessage()` / `menu_t`, and their
 * `{system_settings}` tokens, literal `<…>` text, markdown, and lone apostrophes
 * deliberately are NOT valid ICU: running them through the parser would
 * false-flag valid raw copy. Their `{token}`s are guarded by the parity check.
 *
 * What they get INSTEAD is the mirror rule: a raw value must not carry ICU
 * escaping. `''` is ICU's escape for one apostrophe, and nothing collapses it on
 * the raw path, so `Cmdr can''t` puts two apostrophes in the real macOS menu bar.
 * The two rules together are one question, "is this value written in the grammar
 * of its own family?", which is why one check owns both.
 *
 * `en` is checked too (`includeBaseLocale`), unlike in the other locale checks:
 * this rule is about a catalog's own syntax, not about how a translation stands
 * against its source, so the base catalog is subject to it as much as any locale.
 *
 * Library module invoked by `i18n-check-catalogs.ts` and `i18n-check-locale.ts`.
 */

import { parseMessage, isRawKey, platformBranches } from './i18n-catalog-lib.ts'
import { isNativeKey } from './gen-native-strings-lib.ts'
import { hasRawPlural, parseRawPlurals } from '../src/lib/intl/raw-plural.ts'
import { runLocaleCheck } from './i18n-locale-check-lib.ts'
import type { LocaleCheckOptions } from './i18n-locale-check-lib.ts'

/**
 * Returns what's wrong with a value's syntax for ITS family, or `null` if it's
 * fine: an ICU parse error for an ICU key, ICU escaping for a raw one. Exposed
 * for unit tests.
 * @param key the message key (decides which family's grammar applies)
 * @param localeValue the locale's value
 */
export function icuError(key: string, localeValue: string): string | null {
  if (isRawKey(key)) {
    // No ICU engine on this path, so `''` is not an escape, it's two apostrophes
    // on screen (in the real macOS menu bar, for the native families).
    if (localeValue.includes("''")) {
      return "ICU-doubled apostrophe ('') in a raw value: nothing collapses it here, so it renders as two apostrophes; write a single '"
    }
    return rawPluralError(key, localeValue)
  }
  const r = parseMessage(localeValue)
  if (r.ok) return null
  // Collapse newlines so a multi-line parser message stays on one finding line.
  return `invalid ICU: ${(r.error ?? 'parse failed').replace(/\s+/g, ' ').trim()}`
}

/** Anything that looks like it means a plural or an ordinal, however it's spaced: what a malformed block starts with. */
const LOOSE_PLURAL_OPENER = /\{\s*[A-Za-z]\w*\s*,\s*(plural|selectordinal)\s*,/g
/** A block's canonical opener, as the runtime reads it. */
const CANONICAL_PLURAL_OPENER = /\{[a-zA-Z][a-zA-Z0-9]*, plural, /g

/**
 * What's wrong with a raw value's `{name, plural, …}` blocks (`src/lib/intl/raw-plural.ts`), or `null`. Each platform
 * branch is read on its own, since a plural may sit inside one. A native key (`menu.*` and the rest Rust draws) may
 * carry none: Rust's `menu_t` has no plural resolver, so the block would render as written.
 */
function rawPluralError(key: string, value: string): string | null {
  for (const { text } of platformBranches(value)) {
    const loose = text.match(LOOSE_PLURAL_OPENER)?.length ?? 0
    if (loose === 0) continue
    if (isNativeKey(key)) {
      return 'a plural block in a native (Rust-drawn) string: nothing resolves it there, so it renders as written; use a counted-label form'
    }
    if (/'[{}<>]/.test(text)) {
      return "a ' right before a brace in a raw plural: the block reader takes it for ICU quoting and loses the brace; reword or use ’"
    }
    const canonical = text.match(CANONICAL_PLURAL_OPENER)?.length ?? 0
    if (canonical !== loose || !hasRawPlural(text) || parseRawPlurals(text) === null) {
      return 'malformed raw plural block: write `{count, plural, one {…} other {…}}` in canonical spelling (one space after each comma), with an `other` branch, CLDR category or `=N` selectors only, no repeats, and no plural (or `selectordinal`) inside a branch'
    }
  }
  return null
}

/**
 * Runs the ICU-validity check over the catalogs under `messagesRoot`.
 * @param opts.messagesRoot override the `messages/` root (for tests)
 * @param opts.write output sink, one line at a time (for tests)
 */
export function runIcuCheck(opts: LocaleCheckOptions = {}): number {
  return runLocaleCheck({
    title: 'Message syntax',
    messagesRoot: opts.messagesRoot,
    write: opts.write,
    only: opts.only,
    includeBaseLocale: true,
    summaryLine: (count) =>
      `${String(count)} message(s) not written in their family's grammar (invalid ICU, or ICU escaping in a raw value):`,
    inspectLocale: ({ catalog, findings }) => {
      for (const [key, localeValue] of Object.entries(catalog.messages)) {
        const detail = icuError(key, localeValue)
        if (detail !== null) findings.add(key, detail)
      }
    },
  })
}
