/* eslint-disable custom/no-isolated-tests -- it reads every frontend source as TEXT: its subject is the literals written there, which no import hands over */
/**
 * `error-templates.json` holds the string literals of the frontend's error lines and its log categories. The backend
 * signs a frontend error for an automatic report only when both are in it
 * (`src-tauri/src/logging/signature.rs`), which is how a rendered message, with a path in it, can never be signed.
 *
 * Changed an error line? `pnpm vitest run src/lib/logging/error-templates.test.ts -u` rewrites the file.
 */
import { readdirSync, readFileSync } from 'node:fs'
import { join, sep } from 'node:path'
import { describe, expect, it } from 'vitest'

const src = join(import.meta.dirname, '..', '..')

/**
 * Lines that take whatever went wrong anywhere (a throw nobody caught, a crash in a pane or dialog). One signature
 * for all of them would make every new bug look like a known one, so they stay unsigned.
 */
const CATCH_ALLS = [
  'lib/logging/uncaught-errors.ts',
  'lib/file-explorer/pane/PaneBoundary.svelte',
  'lib/ui/boundary/DialogBoundary.svelte',
  'lib/error-reporter/WindowBoundary.svelte',
]

/** A quoted literal right where the call opens: `'…'` or `"…"`, ❌ never a backtick, which can hold a value. */
const LITERAL = String.raw`\(\s*('(?:[^'\\\n]|\\.)*'|"(?:[^"\\\n]|\\.)*")`
const ERROR_CALL = new RegExp(String.raw`\.error${LITERAL}`, 'g')
const CATEGORY_CALL = new RegExp(String.raw`\bgetAppLogger${LITERAL}`, 'g')

/** What a literal says once JavaScript has read it. */
function valueOf(literal: string): string {
  const body = literal.slice(1, -1)
  const known: Record<string, string> = { n: '\n', t: '\t' }
  return body.replace(/\\(.)/g, (_, char: string) => known[char] ?? char)
}

function literalsOf(source: string, call: RegExp): string[] {
  return [...source.matchAll(call)].map((match) => valueOf(match[1]))
}

/** The shipped sources: no tests, and no generated bindings. */
function sources(): { path: string; text: string }[] {
  return readdirSync(src, { recursive: true, encoding: 'utf8' })
    .map((path) => path.split(sep).join('/'))
    .filter((path) => /\.(ts|svelte)$/.test(path) && !/\.test\.ts$|(^|\/)bindings\.ts$/.test(path))
    .map((path) => ({ path, text: readFileSync(join(src, path), 'utf8') }))
}

const sorted = (values: string[]) => [...new Set(values)].sort()

describe('error-templates.json', () => {
  it('holds every string literal the frontend logs an error with', async () => {
    const files = sources()
    for (const path of CATCH_ALLS) expect(files.map((file) => file.path)).toContain(path)
    const list = {
      categories: sorted(files.flatMap((file) => literalsOf(file.text, CATEGORY_CALL))),
      templates: sorted(
        files.filter((file) => !CATCH_ALLS.includes(file.path)).flatMap((file) => literalsOf(file.text, ERROR_CALL)),
      ),
    }
    await expect(`${JSON.stringify(list, null, 2)}\n`).toMatchFileSnapshot('./error-templates.json')
  })

  it('reads a literal the way JavaScript does, and skips anything that could hold a value', () => {
    const source = [
      String.raw`log.error('Couldn\'t save:\n{error}', { error })`,
      `log.error(\n  "Couldn't stop {name}",`,
      'log.error(`Missing: ${list}`)',
      'log.error(message, { error })',
      "log.error(prefix + 'x')",
      "console.warn('not an error')",
    ].join('\n')
    expect(literalsOf(source, ERROR_CALL)).toEqual(["Couldn't save:\n{error}", "Couldn't stop {name}"])
  })
})
