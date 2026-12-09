/**
 * The inline `<script>`s in `src/app.html`, for the tests that run them: the old-WebKit boot
 * guard (`app-boot-guard.test.ts`) and the theme preboot (`app-theme-preboot.test.ts`). Both run
 * before any module can parse, on the oldest WebKit Cmdr meets, so both must stay ES5; this is
 * the one sweep that holds EVERY inline script to it, so a third one can't slip past.
 */
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

const SHELL = join(import.meta.dirname, '..', 'src', 'app.html')

/** Every inline script's JavaScript, exactly as it ships, in document order. */
export function shellScripts(): string[] {
  const html = readFileSync(SHELL, 'utf8')
  return [...html.matchAll(/<script>([\s\S]*?)<\/script>/gi)].map((match) => match[1])
}

/** The one inline script carrying `marker`. Throws when none or several do. */
export function shellScript(marker: string): string {
  const carrying = shellScripts().filter((script) => script.includes(marker))
  if (carrying.length !== 1) {
    throw new Error(`\`src/app.html\` has ${String(carrying.length)} inline scripts carrying \`${marker}\`, not one`)
  }
  return carrying[0]
}

/** A script with its comments removed, for the syntax sweep. */
export function withoutComments(source: string): string {
  return source.replace(/\/\*[\s\S]*?\*\//g, ' ').replace(/\/\/[^\n]*/g, ' ')
}

/**
 * ❗ Every one of these parses fine in Node and in vitest, and NONE of them parses on the Safari
 * the inline scripts exist for. The script would die silently.
 */
export const ES5_BANNED: [RegExp, string][] = [
  [/(^|[^\w.])(const|let)\s/, '`const` / `let` (Safari 10 in strict mode, but these scripts are the belt AND braces)'],
  [/=>/, 'arrow functions'],
  [/`/, 'template literals'],
  [/\?\./, 'optional chaining (Safari 13.1)'],
  [/\?\?/, 'nullish coalescing (Safari 13.1)'],
  [/(\|\||&&|\?\?)=/, 'logical assignment (Safari 14), the exact syntax that makes the bundle unparseable'],
  [/(^|[^\w.])class\s+\w/, 'class syntax'],
  [/\.\.\./, 'spread / rest'],
  [/(^|[^\w.])async\s/, '`async` functions'],
  [/(^|[^\w.])for\s*\(\s*\w+\s+of\s/, '`for … of`'],
]
