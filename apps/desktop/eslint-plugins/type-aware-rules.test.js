/**
 * Keeps the two linters that share the type-aware rules (`type-aware-rules.js`) honest: ESLint runs
 * them on `.svelte` files, oxlint on `.ts` files, and a gap between them is a rule that silently
 * stopped running. A typescript-eslint or oxlint upgrade that opens one goes red here.
 */
import { execFileSync, spawnSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, dirname, join, relative } from 'node:path'
import { fileURLToPath } from 'node:url'
import { ESLint } from 'eslint'
import tseslint from 'typescript-eslint'
import { afterAll, beforeAll, describe, expect, it } from 'vitest'
import { seeds } from './fixtures/type-aware-rules/seeds.js'
import { eslintOnlyTypeAwareRules, isTypeAware, typeAwareRules } from './type-aware-rules.js'

const appDir = join(dirname(fileURLToPath(import.meta.url)), '..')
const names = (rules) => Object.keys(rules).map((id) => id.replace('@typescript-eslint/', ''))
const ruleNames = names(typeAwareRules)
/** The rules oxlint lacks, which ESLint runs on `src/`'s `.ts` files instead. */
const eslintOnly = names(eslintOnlyTypeAwareRules)
// Real compilers over real programs, on machines that run several suites at once.
const timeout = 180_000

const seedTsconfig = {
  compilerOptions: {
    strict: true,
    noEmit: true,
    target: 'ES2022',
    module: 'ESNext',
    moduleResolution: 'bundler',
    lib: ['ES2022', 'DOM', 'DOM.Iterable'],
    types: [],
  },
  include: ['**/*.ts'],
}

/** The `lint:types` script, as the lane runs it, over `args` only. */
function runLintTypes(args) {
  const run = spawnSync('pnpm', ['--silent', 'run', 'lint:types', ...args], {
    cwd: appDir,
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  })
  if (run.error) throw run.error
  return run.stdout
}

/** oxlint's findings in `dir` as `{ file, line, rule }`; an unused directive has no rule. */
function oxlintFindings(dir) {
  const out = runLintTypes(['--format', 'json', dir])
  return JSON.parse(out.slice(out.indexOf('{'))).diagnostics.map((d) => ({
    file: basename(d.filename),
    line: d.labels[0]?.span.line,
    rule: d.code?.match(/^typescript\((.+)\)$/)?.[1] ?? null,
  }))
}

const asKeys = (findings) => [...new Set(findings.map((f) => `${f.file}:${f.line} ${f.rule}`))].sort()

let root
/** Makes a TypeScript project holding `files` and returns its directory. */
function project(name, files) {
  const dir = join(root, name)
  mkdirSync(dir)
  writeFileSync(join(dir, 'tsconfig.json'), JSON.stringify(seedTsconfig))
  for (const [file, code] of Object.entries(files)) writeFileSync(join(dir, file), code + '\n')
  return dir
}

beforeAll(() => {
  root = realpathSync(mkdtempSync(join(tmpdir(), 'cmdr-type-aware-rules-')))
})
afterAll(() => {
  rmSync(root, { recursive: true, force: true })
})

describe('the type-aware rule set', () => {
  it('is on for `.svelte` files in ESLint, which runs only what oxlint lacks on `.ts` files', { timeout }, async () => {
    const eslint = new ESLint({ cwd: appDir })
    const typeAwareOn = async (file) => {
      const { rules } = await eslint.calculateConfigForFile(join(appDir, file))
      return Object.keys(rules).filter((id) => isTypeAware(id) && rules[id][0] !== 0)
    }
    expect((await typeAwareOn('src/lib/ui/Button.svelte')).sort()).toEqual(Object.keys(typeAwareRules).sort())
    // A rule switched on for `.ts` in `eslint.config.js` belongs in `type-aware-rules.js`.
    for (const file of ['src/a.ts', 'src/a.svelte.ts', 'src/a.test.ts']) {
      expect(await typeAwareOn(file), file).toEqual(Object.keys(eslintOnlyTypeAwareRules))
    }
    for (const file of ['scripts/a.ts', 'test/e2e-playwright/a.ts']) expect(await typeAwareOn(file), file).toEqual([])
  })

  it('exists in oxlint, rule for rule, except the ones listed as missing there', { timeout }, () => {
    const known = JSON.parse(runLintTypes(['--rules', '--format', 'json']))
      .filter((rule) => rule.scope === 'typescript' && rule.type_aware)
      .map((rule) => rule.value)
    expect(ruleNames.filter((name) => !known.includes(name))).toEqual(eslintOnly)
  })

  it('has a seeded violation per rule', () => {
    expect(Object.keys(seeds).sort()).toEqual([...ruleNames].sort())
    expect(Object.keys(seeds).filter((name) => !seeds[name].includes('// !'))).toEqual([])
  })

  it('reports the same lines from both linters, the seeded ones included', { timeout }, async () => {
    const dir = project('seeds', Object.fromEntries(Object.entries(seeds).map(([name, code]) => [`${name}.ts`, code])))
    const eslint = new ESLint({
      cwd: dir,
      overrideConfigFile: true,
      overrideConfig: {
        files: ['**/*.ts'],
        plugins: { '@typescript-eslint': tseslint.plugin },
        languageOptions: {
          parser: tseslint.parser,
          parserOptions: { projectService: true, tsconfigRootDir: dir },
        },
        rules: typeAwareRules,
      },
    })
    const fromESLint = (await eslint.lintFiles(['*.ts'])).flatMap((result) =>
      result.messages.map((message) => ({
        file: basename(result.filePath),
        line: message.line,
        rule: message.ruleId?.replace('@typescript-eslint/', '') ?? message.message,
      })),
    )
    const isESLintOnly = (key) => eslintOnly.some((name) => key.endsWith(` ${name}`))
    const allFromESLint = asKeys(fromESLint)
    const fromOxlint = asKeys(oxlintFindings(dir))
    const seeded = Object.entries(seeds).flatMap(([name, code]) =>
      code.split('\n').flatMap((line, i) => (line.includes('// !') ? [`${name}.ts:${i + 1} ${name}`] : [])),
    )
    expect(seeded.filter((key) => !allFromESLint.includes(key))).toEqual([])
    expect(fromOxlint).toEqual(allFromESLint.filter((key) => !isESLintOnly(key)))
  })
})

describe('the oxlint half', () => {
  it('lints exactly the `.ts` files ESLint does', { timeout }, async () => {
    const eslint = new ESLint({ cwd: appDir })
    const tracked = execFileSync('git', ['ls-files', '--', '*.ts'], { cwd: appDir, encoding: 'utf8' })
      .split('\n')
      .filter(Boolean)
    const byESLint = []
    for (const file of tracked) if (!(await eslint.isPathIgnored(join(appDir, file)))) byESLint.push(file)
    const byOxlint = new Set(
      runLintTypes(['--debug', 'files'])
        .split('\n')
        .map((line) => relative(appDir, join(appDir, line.trim()))),
    )
    expect(byESLint.length).toBeGreaterThan(1000)
    expect(byESLint.filter((file) => !byOxlint.has(file))).toEqual([])
    expect([...byOxlint].filter((file) => file && !file.endsWith('.ts'))).toEqual([])
  })

  it('honors `oxlint-disable`, reports a stale one, and leaves `eslint-disable` to ESLint', { timeout }, () => {
    const dir = project('directives', {
      'used.ts': `// oxlint-disable-next-line typescript/no-implied-eval -- reason\nexport const f = new Function('')`,
      'stale.ts': `// oxlint-disable-next-line typescript/no-implied-eval -- reason\nexport const f = 1`,
      'eslint.ts': `// eslint-disable-next-line @typescript-eslint/no-implied-eval -- reason\nexport const f = new Function('')`,
      'stale-eslint.ts': `// eslint-disable-next-line @typescript-eslint/no-implied-eval -- reason\nexport const f = 1`,
    })
    expect(asKeys(oxlintFindings(dir))).toEqual(['eslint.ts:2 no-implied-eval', 'stale.ts:1 null'])
  })
})
