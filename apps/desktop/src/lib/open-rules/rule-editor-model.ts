/**
 * The rule editor's pure parts: reading the extensions field, showing a rule's
 * extensions, and building the app chooser's rows. The Settings card and its editor
 * (`settings/sections/OpenRulesCard.svelte`, `OpenRuleEditor.svelte`) render these.
 *
 * The backend validates every save (`OpenRuleRefusal`), so the parse here only
 * normalizes what people type; it never refuses.
 */

import { formatUnitList } from '#lib/intl/list-format.js'
import type { OpenRuleAppChoice, RuleApp } from '#lib/tauri-commands/index.js'

/** The app chooser's "Choose an app…" row. Never an app key: those are bundle ids or absolute paths. */
export const CHOOSE_RULE_APP_VALUE = '__choose_rule_app__'

/**
 * The extensions in what someone typed: `flac, mp3`, `.flac .mp3`, and `*.flac` all
 * read as `['flac', 'mp3']`. Lowercase, no leading dots, no repeats, in typed order.
 */
export function parseExtensionsInput(text: string): string[] {
  const seen = new Set<string>()
  for (const word of text.split(/[\s,;]+/)) {
    const extension = word.replace(/^\*?\.+/, '').toLowerCase()
    if (extension.length > 0) seen.add(extension)
  }
  return [...seen]
}

/** A rule's extensions as the list shows them: `.flac, .mp3`, joined the UI language's way. */
export function formatExtensions(extensions: readonly string[]): string {
  return formatUnitList(extensions.map((extension) => `.${extension}`))
}

/** A rule's extensions as the editor's field starts out: `flac, mp3`. */
export function extensionsFieldText(extensions: readonly string[]): string {
  return extensions.join(', ')
}

/** One app's identity: its bundle id where it has one, else its path. Two rules with the same key name the same app. */
export function ruleAppKey(app: RuleApp): string {
  return app.bundleId ?? app.path
}

/** One app chooser row: the app, and the icon when there is one. */
export interface RuleAppOption {
  value: string
  label: string
  iconUrl?: string
}

/**
 * The chooser's rows: the OS's default app first, the other candidates in the
 * backend's order, then any `extraApps` the candidates don't list (the rule's current
 * app, an app picked through the picker), then "Choose an app…".
 */
export function ruleAppOptions(
  candidates: readonly OpenRuleAppChoice[],
  extraApps: readonly RuleApp[],
  chooseLabel: string,
): RuleAppOption[] {
  const ordered = [...candidates.filter((c) => c.isDefault), ...candidates.filter((c) => !c.isDefault)]
  const options: RuleAppOption[] = []
  const listed = new Set<string>()
  for (const candidate of ordered) {
    const key = ruleAppKey(candidate.app)
    if (listed.has(key)) continue
    listed.add(key)
    options.push({
      value: key,
      label: candidate.app.displayName,
      ...(candidate.icon != null && { iconUrl: candidate.icon }),
    })
  }
  for (const app of extraApps) {
    const key = ruleAppKey(app)
    if (listed.has(key)) continue
    listed.add(key)
    options.push({ value: key, label: app.displayName })
  }
  options.push({ value: CHOOSE_RULE_APP_VALUE, label: chooseLabel })
  return options
}

/** The app behind a chooser row, from the candidates and the extras the rows were built from. */
export function appForKey(
  key: string,
  candidates: readonly OpenRuleAppChoice[],
  extraApps: readonly RuleApp[],
): RuleApp | null {
  const fromCandidates = candidates.find((c) => ruleAppKey(c.app) === key)
  if (fromCandidates) return fromCandidates.app
  return extraApps.find((app) => ruleAppKey(app) === key) ?? null
}
