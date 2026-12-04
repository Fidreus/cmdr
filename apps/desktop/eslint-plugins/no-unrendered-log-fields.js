/**
 * ESLint rule: every property passed to a LogTape logger must appear as a
 * placeholder in that call's message template.
 *
 * Rationale: the frontend log bridge (`src/lib/logging/log-bridge.ts`) forwards
 * ONLY the rendered message string to Rust. `FrontendLogEntry` carries
 * `level`, `category`, and `message`, and nothing reads `record.properties`, so
 * a field the template never names is discarded at the IPC boundary: it reaches
 * neither the log file nor an error-report bundle. The loss is silent, and it
 * bites exactly when it costs the most.
 *
 * Gotcha/Why: ERR-BPAPM (2026-09-08) was a trash refused by
 * `NSFileManager.trashItemAtURL`. The frontend logged
 * `log.error('{op} error: {errorType}', { op, errorType, error })`, so the
 * bundle recorded `Trash error: io_error` and the `error` payload holding the
 * OS's actual reason never left the renderer. The reason is unrecoverable.
 *
 * Applies at EVERY level, not just error/warn: the bridge drops properties the
 * same way for `debug` and `info`, so an unrendered `{ id }` there is the same
 * defect with a quieter failure mode.
 *
 * Placeholder parsing mirrors LogTape 2.3.0's `parseMessageTemplate`:
 *   - `{{` escapes a literal brace and starts no placeholder,
 *   - a `{` with no closing `}` is literal text,
 *   - the key is trimmed, so `{ count }` renders `count`,
 *   - `{*}` renders the whole properties bag, so nothing can be dropped,
 *   - nested access (`{error.message}`, `{error?.cause}`, `{items[0]}`)
 *     renders its ROOT field, so `error` and `items` count as rendered.
 *
 * Only app loggers are checked (`app-logger-calls.js` says which receivers
 * count), so `console.error` (whose second argument really is printed) and
 * unrelated `.error()` methods are never flagged.
 *
 * Opt out per-line if a field is deliberately carried for a non-bridge sink:
 *   // eslint-disable-next-line cmdr/no-unrendered-log-fields -- <reason>
 */

import {
  appLoggerCallVisitors,
  parsePlaceholders,
  propertiesObject,
  propertyKeyName,
  rootField,
} from './app-logger-calls.js'

/** @type {import('eslint').Rule.RuleModule} */
export default {
  meta: {
    type: 'problem',
    docs: {
      description:
        'Every property passed to a logger must appear as a placeholder in the message: the frontend log bridge forwards only the rendered string, so unrendered fields are silently discarded.',
      recommended: true,
    },
    messages: {
      unrenderedField:
        '`{{ field }}` is passed to the logger but never rendered by the message, so the log bridge discards it: it reaches neither the log file nor an error-report bundle. Add `{{{ field }}}` to the template (or `{{{ field }}.someProp}` for one field of it), or drop the property.',
    },
    schema: [],
  },
  create(context) {
    return appLoggerCallVisitors(context, (node) => {
      const template = node.arguments[0]
      // A computed template can't be analyzed; say nothing rather than guess.
      if (!template || template.type !== 'Literal' || typeof template.value !== 'string') return

      const properties = propertiesObject(node.arguments[1])
      if (!properties) return

      // A spread makes the key set unknowable, so checking the rest would
      // report fields the spread might legitimately be renaming around.
      if (properties.properties.some((property) => property.type === 'SpreadElement')) return

      const { keys, rendersEverything } = parsePlaceholders(template.value)
      if (rendersEverything) return
      const rendered = new Set(keys.map(rootField))

      for (const property of properties.properties) {
        if (property.type !== 'Property') continue
        const key = propertyKeyName(property)
        if (key === null || rendered.has(key)) continue
        context.report({ node: property, messageId: 'unrenderedField', data: { field: key } })
      }
    })
  },
}
