import { RuleTester } from 'eslint'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import tseslint from 'typescript-eslint'
import noUnredactedLogPlaceholder from './no-unredacted-log-placeholder.js'
import noUnrenderedLogFields from './no-unrendered-log-fields.js'

// With type information, a call counts by its receiver's TYPE (LogTape's `Logger`), so a logger
// that arrives as a parameter or a field is checked like a local `getAppLogger(...)` binding.
// Exercised through two of the rules that share the resolver.
const fixtureDir = join(dirname(fileURLToPath(import.meta.url)), 'fixtures', 'app-logger-calls')
const filename = join(fixtureDir, 'file.ts')

const ruleTester = new RuleTester({
  languageOptions: {
    parser: tseslint.parser,
    parserOptions: {
      project: join(fixtureDir, 'tsconfig.json'),
      tsconfigRootDir: fixtureDir,
      // See `webkit-floor-dom.test.js`: under `CI=true` the program would be built once from disk.
      disallowAutomaticSingleRunInference: true,
    },
  },
})

const header = `import type { Logger } from '@logtape/logtape'\n`
const unredacted = (name) => ({ messageId: 'unredacted', data: { name } })

ruleTester.run('app-logger-calls (typed): no-unredacted-log-placeholder', noUnredactedLogPlaceholder, {
  valid: [
    // Not a Logger: an object of our own with a `.warn` method.
    {
      code: `const sink = { warn: (m: string, p: object) => {} }\nsink.warn('{sourcePath}', { sourcePath: 'x' })`,
      filename,
    },
    // `console` prints its second argument; never the bridge's.
    { code: `console.warn('{sourcePath}', { sourcePath: 'x' })`, filename },
    { code: `${header}export function f(log: Logger, path: string) { log.warn('{path}', { path }) }`, filename },
  ],
  invalid: [
    {
      code: `${header}export function f(log: Logger, sourcePath: string) { log.warn('{sourcePath}', { sourcePath }) }`,
      filename,
      errors: [unredacted('sourcePath')],
    },
    {
      code: `${header}interface Deps { log: Logger }\nexport function f(deps: Deps, sourcePath: string) { deps.log.warn('{sourcePath}', { sourcePath }) }`,
      filename,
      errors: [unredacted('sourcePath')],
    },
    {
      code: `${header}export class C { constructor(private log: Logger) {}\n go(sourcePath: string) { this.log.info('{sourcePath}', { sourcePath }) } }`,
      filename,
      errors: [unredacted('sourcePath')],
    },
    // An optional logger is still a logger.
    {
      code: `${header}export function f(log: Logger | undefined, sourcePath: string) { log?.warn('{sourcePath}', { sourcePath }) }`,
      filename,
      errors: [unredacted('sourcePath')],
    },
  ],
})

ruleTester.run('app-logger-calls (typed): no-unrendered-log-fields', noUnrenderedLogFields, {
  valid: [
    { code: `${header}export function f(log: Logger, error: unknown) { log.warn('{error}', { error }) }`, filename },
  ],
  invalid: [
    {
      code: `${header}interface Deps { log: Logger }\nexport function f(deps: Deps, error: unknown) { deps.log.warn('Boom', { error }) }`,
      filename,
      errors: [{ messageId: 'unrenderedField', data: { field: 'error' } }],
    },
  ],
})
