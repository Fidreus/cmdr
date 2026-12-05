/**
 * Shared by the rules that check calls on a LogTape logger: finding them, and reading the
 * properties argument.
 *
 * Which calls count, so `console.error` (whose second argument really is printed) and unrelated
 * `.error()` methods are never flagged:
 *   - With type information (the verdict lanes, `eslint-typecheck-*`): any receiver whose type is
 *     LogTape's `Logger`, wherever it came from: a `getAppLogger(...)` binding, a `log: Logger`
 *     parameter, a `deps.log` or `this.log` field.
 *   - Without it (the `ESLINT_NO_TYPECHECK=1` safe-fix pass): only identifiers bound from
 *     `getAppLogger(...)` in the same file, the one shape readable without types.
 */

const logMethods = new Set(['debug', 'info', 'warn', 'error', 'fatal'])

/**
 * Whether a TS type is LogTape's `Logger` (or that, optional).
 *
 * @param {import('typescript').TypeChecker} checker
 * @param {import('typescript').Type} type
 * @returns {boolean}
 */
function isLogTapeLogger(checker, type) {
  const symbol = checker.getNonNullableType(type).getSymbol()
  if (!symbol || symbol.getName() !== 'Logger') return false
  return (symbol.getDeclarations() ?? []).some((declaration) =>
    declaration.getSourceFile().fileName.includes('@logtape/logtape'),
  )
}

/**
 * Visitors that hand `onLoggerCall` every `<logger>.<level>(...)` call on an app logger (see the
 * file comment for which receivers count), on `Program:exit` once every binding is known.
 *
 * @param {import('eslint').Rule.RuleContext} context
 * @param {(node: import('estree').CallExpression) => void} onLoggerCall
 * @returns {import('eslint').Rule.RuleListener}
 */
export function appLoggerCallVisitors(context, onLoggerCall) {
  const services = context.sourceCode.parserServices
  const checker = services?.program ? services.program.getTypeChecker() : null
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
        callee.property.type !== 'Identifier' ||
        !logMethods.has(callee.property.name)
      ) {
        return
      }
      if (checker) {
        const receiver = services.esTreeNodeToTSNodeMap.get(callee.object)
        if (isLogTapeLogger(checker, checker.getTypeAtLocation(receiver))) onLoggerCall(node)
        return
      }
      if (callee.object.type === 'Identifier') pendingCalls.push({ node, loggerName: callee.object.name })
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
