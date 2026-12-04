/**
 * ESLint rule: a log placeholder shaped like a path, a name, a host, a volume or
 * device ID, or text a user typed must be one the frontend log bridge redacts.
 *
 * Rationale: `src/lib/logging/log-bridge.ts` marks a placeholder's value (so an
 * error report hashes it) only if the placeholder's name is a key in
 * `src/lib/logging/redactor-placeholders.json`. Any other name renders as plain
 * text, and warn+ plus the `debugCategories` reach every error-report bundle.
 *
 * Gotcha/Why: cr#142 (2026-12-04). `[FilePane] loadDirectory called` logged
 * `{selectName}`, which the table didn't list, so the raw name of the item under
 * the cursor rode every bundle. Seven more path and name placeholders had the
 * same gap. This rule reads the bridge's table itself, so the two can't drift.
 *
 * Flags, on every app logger call (`app-logger-calls.js`):
 *   - a placeholder whose name is identity-shaped (`isIdentityShaped`) and
 *     neither in the table nor in `NON_USER_PLACEHOLDERS`,
 *   - under `{*}`, any identity-shaped property key: the bag renders as one value,
 *     never looked up in the table,
 *   - nested access to one (`{entry.path}`): the bridge looks up the whole
 *     `entry.path`, which no table key matches, so it goes out raw,
 *   - a padded placeholder (`{ path }`): the bridge's placeholder scan skips it,
 *     so the WHOLE line joins unmarked,
 *   - an identity-shaped value spliced into a template literal (`${sourcePath}`).
 *
 * Fix: rename the placeholder to a table key with the right kind (`{path}`,
 * `{name}`, `{volumeId}`, …), or add a new key to the table when no existing one
 * fits. Allowlist in `NON_USER_PLACEHOLDERS` only a value no user ever chose or
 * owns, with its reason.
 */

import bridgeTable from '../src/lib/logging/redactor-placeholders.json' with { type: 'json' }
import { appLoggerCallVisitors, parsePlaceholders, propertiesObject, propertyKeyName } from './app-logger-calls.js'

/** The bridge's own table: every key here is marked on its way to a report. */
export const REDACTED_PLACEHOLDERS = new Set(Object.keys(bridgeTable))

/**
 * Identity-shaped names whose values never come from a user, each with why. Keep
 * it small: a value a user typed, chose, or owns (a file, a folder, a server, a
 * share, an account) belongs in the bridge's table instead.
 *
 * @type {Readonly<Record<string, string>>}
 */
export const NON_USER_PLACEHOLDERS = {
  appName: 'the name of an installed app Cmdr launches or detects, a vendor product name like "Finder"',
  eventName: 'a Tauri or DOM event name the code defines, like "tauri://drag-drop"',
  sectionPath: 'the settings sidebar’s section labels joined with " > ", app UI text like "General > Appearance"',
}

/**
 * Name shapes a report must hash, from the bridge table's kinds (path, dir, name,
 * volume, host, user). `Url` is deliberately out: the backend redactor's
 * `remote_url` scanner rewrites every URL in free text whatever its placeholder
 * (`src-tauri/src/redact/DETAILS.md`).
 */
const IDENTITY_SUFFIXES = [
  'Path',
  'Paths',
  'Dir',
  'Dirs',
  'Folder',
  'Name',
  'Names',
  'Host',
  'Server',
  'Share',
  'Volume',
  'VolumeId',
  'DeviceId',
  'User',
  'Username',
  // Text a user typed: a search, a query, a field's contents. It can hold anything, a name or
  // a path included, and the redactor has no way to find it inside a line.
  'Query',
  'Search',
  'Term',
  'Text',
]
const SUFFIX_RE = new RegExp(`[a-z0-9](${IDENTITY_SUFFIXES.join('|')})$`)
const EXACT = new Set([...IDENTITY_SUFFIXES.map((s) => s[0].toLowerCase() + s.slice(1)), 'filename', 'file', 'volId'])

/**
 * Whether a name reads as a path, a file or folder name, a host, a share, typed text, a
 * volume or device ID, or an account: the values a report must hash.
 *
 * @param {string} name
 * @returns {boolean}
 */
export function isIdentityShaped(name) {
  return EXACT.has(name) || SUFFIX_RE.test(name)
}

/** @param {string} name */
function isCovered(name) {
  return REDACTED_PLACEHOLDERS.has(name) || Object.hasOwn(NON_USER_PLACEHOLDERS, name)
}

/**
 * The name a spliced expression reads as: an identifier, or the last property of
 * a member chain (`entry.name` → `name`).
 *
 * @param {import('estree').Node} node
 * @returns {string | null}
 */
function splicedName(node) {
  if (node.type === 'ChainExpression') return splicedName(node.expression)
  if (node.type === 'TSNonNullExpression') return splicedName(node.expression)
  if (node.type === 'Identifier') return node.name
  if (node.type === 'MemberExpression' && !node.computed && node.property.type === 'Identifier') {
    return node.property.name
  }
  return null
}

/** @type {import('eslint').Rule.RuleModule} */
export default {
  meta: {
    type: 'problem',
    docs: {
      description:
        'A path-, name-, or identity-shaped log placeholder must be one the log bridge redacts (`redactor-placeholders.json`), or its raw value reaches error reports.',
      recommended: true,
    },
    messages: {
      unredacted:
        '`{{ name }}` reads as a path, name, or identity, but the log bridge only marks the placeholders in `src/lib/logging/redactor-placeholders.json`, so its raw value reaches error reports. Rename it to a key there with the right kind (`{path}`, `{name}`, `{volumeId}`, …), add a key, or, for a value no user ever chose, allowlist it in this rule with a reason.',
      nested:
        '`{{ name }}` is nested access, and the bridge looks up the whole `{{ name }}`, which no redactor key matches, so the value goes out raw. Pass it as its own property named from `src/lib/logging/redactor-placeholders.json`.',
      padded:
        '`{ {{ name }} }` is padded, and the bridge’s placeholder scan skips padded placeholders, so the whole line goes out unredacted. Write `{{{ name }}}`.',
      bag: '`{{ name }}` reads as a path, name, or identity, and `{*}` renders the whole properties bag without consulting the redactor table, so its raw value reaches error reports. Name each value in the template as its own placeholder from `src/lib/logging/redactor-placeholders.json`.',
      spliced:
        '`{{ name }}` is spliced into the log text, so it is never marked and its raw value reaches error reports. Pass it as a placeholder named from `src/lib/logging/redactor-placeholders.json`.',
    },
    schema: [],
  },
  create(context) {
    return appLoggerCallVisitors(context, (node) => {
      const template = node.arguments[0]
      if (!template) return

      if (template.type === 'TemplateLiteral') {
        for (const expression of template.expressions) {
          const name = splicedName(expression)
          if (name !== null && isIdentityShaped(name)) {
            context.report({ node: expression, messageId: 'spliced', data: { name } })
          }
        }
        return
      }
      if (template.type !== 'Literal' || typeof template.value !== 'string') return

      const reported = new Set()
      /**
       * @param {string} name
       * @param {import('estree').Node} at
       */
      const check = (name, at) => {
        if (reported.has(name)) return
        const segments = name.split(/[.[\]?]+/).filter(Boolean)
        if (segments.length > 1) {
          if (segments.some(isIdentityShaped)) {
            reported.add(name)
            context.report({ node: at, messageId: 'nested', data: { name } })
          }
          return
        }
        if (isIdentityShaped(name) && !isCovered(name)) {
          reported.add(name)
          context.report({ node: at, messageId: 'unredacted', data: { name } })
        }
      }

      const { keys, paddedKeys, rendersEverything } = parsePlaceholders(template.value)
      for (const key of keys) {
        if (paddedKeys.has(key) && (isIdentityShaped(key) || REDACTED_PLACEHOLDERS.has(key))) {
          reported.add(key)
          context.report({ node: template, messageId: 'padded', data: { name: key } })
          continue
        }
        check(key, template)
      }

      // Only `{*}` renders the properties bag (an unrendered property is
      // `cmdr/no-unrendered-log-fields`'s to report), and it renders it as one
      // value: the bridge never looks its keys up in the table, so even a key
      // the table lists goes out raw.
      if (!rendersEverything) return
      const properties = propertiesObject(node.arguments[1])
      if (!properties) return
      for (const property of properties.properties) {
        if (property.type !== 'Property') continue
        const key = propertyKeyName(property)
        if (key === null || !isIdentityShaped(key) || Object.hasOwn(NON_USER_PLACEHOLDERS, key)) continue
        context.report({ node: property, messageId: 'bag', data: { name: key } })
      }
    })
  },
}
