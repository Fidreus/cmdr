/**
 * Shared by the rules that check calls on a LogTape logger: finding them, and reading the
 * properties argument.
 *
 * Only loggers bound from `getAppLogger(...)` count, so `console.error` (whose second argument
 * really is printed) and unrelated `.error()` methods are never flagged.
 */

const logMethods = new Set(['debug', 'info', 'warn', 'error', 'fatal'])

/**
 * Visitors that hand `onLoggerCall` every `<logger>.<level>(...)` call on a `getAppLogger(...)`
 * binding in the file, on `Program:exit` once every binding is known.
 *
 * @param {(node: import('estree').CallExpression) => void} onLoggerCall
 * @returns {import('eslint').Rule.RuleListener}
 */
export function appLoggerCallVisitors(onLoggerCall) {
  /** Identifiers bound to a `getAppLogger(...)` result in this file. */
  const loggerNames = new Set()
  /** Candidate calls, checked once every binding is known. */
  const pendingCalls = []

  return {
    VariableDeclarator(node) {
      if (
        node.id.type === 'Identifier' &&
        node.init &&
        node.init.type === 'CallExpression' &&
        node.init.callee.type === 'Identifier' &&
        node.init.callee.name === 'getAppLogger'
      ) {
        loggerNames.add(node.id.name)
      }
    },
    CallExpression(node) {
      const callee = node.callee
      if (
        callee.type !== 'MemberExpression' ||
        callee.computed ||
        callee.object.type !== 'Identifier' ||
        callee.property.type !== 'Identifier' ||
        !logMethods.has(callee.property.name)
      ) {
        return
      }
      pendingCalls.push({ node, loggerName: callee.object.name })
    },
    'Program:exit': function () {
      for (const { node, loggerName } of pendingCalls) {
        if (loggerNames.has(loggerName)) onLoggerCall(node)
      }
    },
  }
}

/**
 * Extract the placeholder keys LogTape would resolve from a message template,
 * following the same scan as `parseMessageTemplate` (LogTape 2.3.0):
 *   - `{{` escapes a literal brace and starts no placeholder,
 *   - a `{` with no closing `}` is literal text,
 *   - the key is trimmed, so `{ count }` renders `count` (`paddedKeys` lists those),
 *   - `{*}` renders the whole properties bag.
 *
 * @param {string} template
 * @returns {{ keys: string[], paddedKeys: Set<string>, rendersEverything: boolean }}
 */
export function parsePlaceholders(template) {
  const keys = []
  const paddedKeys = new Set()
  let rendersEverything = false
  for (let i = 0; i < template.length; i++) {
    const char = template[i]
    if (char === '{') {
      // `{{` is an escaped literal brace, not the start of a placeholder.
      if (template[i + 1] === '{') {
        i++
        continue
      }
      const closeIndex = template.indexOf('}', i + 1)
      // An unterminated `{` is literal text.
      if (closeIndex === -1) continue
      const raw = template.slice(i + 1, closeIndex)
      const key = raw.trim()
      if (key === '*') rendersEverything = true
      else {
        keys.push(key)
        if (raw !== key) paddedKeys.add(key)
      }
      i = closeIndex
    } else if (char === '}' && template[i + 1] === '}') {
      i++
    }
  }
  return { keys, paddedKeys, rendersEverything }
}

/**
 * The field a placeholder resolves against: the segment before the first
 * nested-access operator (`.`, `[`, `?`), so `{error.message}` renders `error`.
 *
 * @param {string} key
 * @returns {string}
 */
export function rootField(key) {
  const cut = key.search(/[.[?]/)
  return cut === -1 ? key : key.slice(0, cut)
}

/**
 * The key of a non-computed object property, or null.
 *
 * @param {import('estree').Property} property
 * @returns {string | null}
 */
export function propertyKeyName(property) {
  if (property.computed) return null
  if (property.key.type === 'Identifier') return property.key.name
  if (property.key.type === 'Literal' && typeof property.key.value === 'string') return property.key.value
  return null
}

/**
 * The object literal a call passes as its properties argument, unwrapping the
 * lazy `() => ({ ... })` form LogTape also accepts. Returns null when the
 * argument isn't a statically readable object.
 *
 * @param {import('estree').Node | undefined} node
 * @returns {import('estree').ObjectExpression | null}
 */
export function propertiesObject(node) {
  if (!node) return null
  if (node.type === 'ObjectExpression') return node
  if (node.type === 'ArrowFunctionExpression' && node.body.type === 'ObjectExpression') return node.body
  return null
}
