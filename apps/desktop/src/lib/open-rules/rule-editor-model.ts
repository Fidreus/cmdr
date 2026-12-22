/**
 * The rule list's pure parts: a rule's apps by role, reading the extensions field, showing a
 * rule's extensions, and building an app chooser's rows. The Settings card and its editor
 * (`settings/sections/OpenRulesCard.svelte`, `OpenRuleEditor.svelte`) render these.
 *
 * The backend validates every save (`OpenRuleRefusal`), so the parse here only
 * normalizes what people type; it never refuses.
 */

import { formatUnitList } from '#lib/intl/list-format.js'
import type { OpenRule, OpenRuleAppChoice, OpenRuleView, RuleApp, RuleRole } from '#lib/tauri-commands/index.js'

/** What a rule can name an app for, in the order the card and the editor show them. */
export const RULE_ROLES: readonly RuleRole[] = ['open', 'view', 'edit']

/** An app chooser's first row: no app for this role. Never an app key: those are bundle ids or absolute paths. */
export const NO_RULE_APP_VALUE = '__no_rule_app__'

/** The app chooser's "Choose an app…" row. Never an app key: those are bundle ids or absolute paths. */
export const CHOOSE_RULE_APP_VALUE = '__choose_rule_app__'

/**
 * The extensions in what someone typed: `flac, mp3`, `.flac .mp3`, and `*.flac` all
 * read as `['flac', 'mp3']`. ASCII-lowercased, no leading dots, no repeats, in typed order.
 */
export function parseExtensionsInput(text: string): string[] {
  const seen = new Set<string>()
  for (const word of text.split(/[\s,;]+/)) {
    // ASCII only, like the backend and the key a file is matched by: `Ä` stays `Ä`.
    const extension = word.replace(/^\*?\.+/, '').replace(/[A-Z]/g, (letter) => letter.toLowerCase())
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

/** An app a rule names, for one role, with its icon while the app is around and has one. */
export interface RuleRoleApp {
  role: RuleRole
  app: RuleApp
  icon: string | null
}

/** The apps a rule names, in role order: only the roles it has one for. */
export function ruleApps(view: OpenRuleView): RuleRoleApp[] {
  return RULE_ROLES.flatMap((role) => {
    const app = view.rule[role]
    return app === null ? [] : [{ role, app, icon: view[role]?.icon ?? null }]
  })
}

/** The apps a rule names that aren't on this computer anymore, each once however many roles it has. */
export function missingRuleApps(view: OpenRuleView): RuleApp[] {
  const missing = new Map<string, RuleApp>()
  for (const role of RULE_ROLES) {
    const app = view.rule[role]
    if (app !== null && view[role]?.resolvedPath == null) missing.set(ruleAppKey(app), app)
  }
  return [...missing.values()]
}

function sameSavedApp(a: RuleApp | null, b: RuleApp | null): boolean {
  if (a === null || b === null) return a === b
  return a.bundleId === b.bundleId && a.path === b.path && a.displayName === b.displayName
}

/** Whether two rules are the same: the same extensions in the same order, and the same apps as saved. */
export function sameRule(a: OpenRule, b: OpenRule): boolean {
  return (
    a.extensions.length === b.extensions.length &&
    a.extensions.every((extension, i) => extension === b.extensions[i]) &&
    RULE_ROLES.every((role) => sameSavedApp(a[role], b[role]))
  )
}

/** One app chooser row: the app, and the icon when there is one. */
export interface RuleAppOption {
  value: string
  label: string
  iconUrl?: string
  separatorBefore?: boolean
}

/** An app the chooser offers beside the candidates, with its icon where one is known. */
export type ExtraRuleApp = Pick<OpenRuleAppChoice, 'app' | 'icon'>

/**
 * The chooser's rows: the row that names no app, then under a line the OS's default app, the
 * other candidates in the backend's order, `extraApp` when the candidates don't list it (the
 * role's current app, or one picked through the picker), and "Choose an app…".
 */
export function ruleAppOptions(
  candidates: readonly OpenRuleAppChoice[],
  extraApp: ExtraRuleApp | null,
  labels: { noApp: string; chooseApp: string },
): RuleAppOption[] {
  const ordered: ExtraRuleApp[] = [...candidates.filter((c) => c.isDefault), ...candidates.filter((c) => !c.isDefault)]
  if (extraApp !== null) ordered.push(extraApp)
  const apps = new Map<string, RuleAppOption>()
  for (const { app, icon } of ordered) {
    const value = ruleAppKey(app)
    if (apps.has(value)) continue
    apps.set(value, { value, label: app.displayName, ...(icon != null && { iconUrl: icon }) })
  }
  const [first, ...rest]: RuleAppOption[] = [
    ...apps.values(),
    { value: CHOOSE_RULE_APP_VALUE, label: labels.chooseApp },
  ]
  return [{ value: NO_RULE_APP_VALUE, label: labels.noApp }, { ...first, separatorBefore: true }, ...rest]
}

/** The app behind a chooser row, from the candidates or `extraApp`, or `null` when neither has it. */
export function appForKey(
  key: string,
  candidates: readonly OpenRuleAppChoice[],
  extraApp: ExtraRuleApp | null,
): ExtraRuleApp | null {
  const candidate = candidates.find((choice) => ruleAppKey(choice.app) === key)
  if (candidate !== undefined) return candidate
  return extraApp !== null && ruleAppKey(extraApp.app) === key ? extraApp : null
}
