/**
 * What the Settings search finds: its keywords, the rows that aren't settings, and one entry of
 * its index. Import them from `types.ts`, which re-exports this file.
 */

import type { MessageKey } from '#lib/intl/keys.gen.js'
import type { Capability } from '#lib/platform/index.js'

/** A catalog key holding a comma-separated list of Settings search keywords. */
export type SearchKeywordsKey = Extract<MessageKey, `settings.${string}.keywords`>

// ============================================================================
// Searchable rows (things the Settings search must find that aren't settings)
//
// A `SearchableRow` gives a non-setting row ("Clear index", "Open log file",
// "Get a license") a searchable identity WITHOUT modelling it as a setting: no
// `SettingsValues` key, no default, nothing read or written. Declarations live
// in a `<Component>.rows.ts` beside the markup they describe, aggregated by
// `sections/searchable-rows.ts`; a row NEVER decides what renders.
//
// The rationale and the guardrails: `DETAILS.md` § "Searchable rows".
// ============================================================================

/**
 * A searchable row's id. The `row:` prefix is what keeps row ids out of
 * `SettingId`'s space; `NoRowPrefixedSettingId` (in `searchable-rows.test.ts`)
 * fails to compile if a `SettingsValues` key ever takes the prefix, and
 * `settingAnchorId(SettingId)` rejects a row id for the same reason.
 */
export type SearchableRowId = `row:${string}`

/** A non-setting row, as authored in its section's `<Component>.rows.ts`. */
export interface SearchableRow {
  id: SearchableRowId
  /**
   * MUST equal the hosting page's section, or the row lands outside that page's
   * section-scoped match set and the page comes up blank on a hit.
   */
  section: string[]
  /** The SAME key the row's rendered label displays, so a hit matches what the user reads. */
  labelKey: MessageKey
  /** i18n KEY of the `SectionCard` title the row sits in (the key that card renders). */
  cardKey?: MessageKey
  /** See `SettingDefinition.keywordsKey`. */
  keywordsKey?: SearchKeywordsKey
  /** See `SettingDefinition.terms`. */
  terms?: string[]
  /**
   * The row renders only where this capability holds (`hasCapability`, `#lib/platform`),
   * so it joins the search index only there. Elsewhere a hit would land on a page with
   * nothing to show for it.
   */
  needsCapability?: Capability
}

/**
 * One entry in the Settings search index: a setting or a searchable row.
 * `SettingDefinition` satisfies this structurally, so merging the two sources is
 * a concatenation.
 */
export interface SearchableEntry {
  id: string
  section: string[]
  label: string
  description: string
  /** See `SettingDefinition.summary`. */
  summary?: string
  card?: string
  /** The keys behind `label` / `card`, so search can index them in another language (the English fallback). */
  labelKey: MessageKey
  cardKey?: MessageKey
  /** See `SettingDefinition.keywordsKey` / `.terms`. */
  keywordsKey?: SearchKeywordsKey
  terms?: string[]
  /** See `SettingDefinition.liveTerms`. */
  liveTerms?: () => readonly string[]
  /** See `SettingDefinition.searchAllLocales`. */
  searchAllLocales?: true
}

export interface SettingSearchResult {
  /** The setting or searchable row that matched. */
  entry: SearchableEntry
  matchedIndices: number[]
  searchableText: string
}
