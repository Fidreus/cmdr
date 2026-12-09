/**
 * A small brace walker over a token stylesheet, for the tests that pin token values
 * (`app-menu.test.ts`, `app-window-material.test.ts`). Enough for a file of custom-property blocks:
 * no nested rules, no strings holding braces.
 */
import { readFileSync } from 'node:fs'
import path from 'node:path'

export interface CssBlock {
  /** The enclosing at-rule preludes, outermost first, like `@media (prefers-color-scheme: dark)`. */
  atRules: string[]
  selector: string
  decls: Map<string, string>
}

/** Reads a stylesheet beside this file. Vitest hands a `.css?raw` import back empty (it skips CSS by default). */
export function readTokenCss(fileName: string): string {
  return readFileSync(path.join(import.meta.dirname, fileName), 'utf8')
}

export function parseBlocks(css: string): CssBlock[] {
  const source = css.replace(/\/\*[\s\S]*?\*\//g, '')
  const blocks: CssBlock[] = []
  const stack: string[] = []
  let cursor = 0
  let pending = ''
  while (cursor < source.length) {
    const ch = source[cursor]
    if (ch === '{') {
      const prelude = pending.trim().replace(/\s+/g, ' ')
      pending = ''
      if (prelude.startsWith('@')) {
        stack.push(prelude)
      } else {
        const end = source.indexOf('}', cursor)
        const decls = new Map<string, string>()
        for (const part of source.slice(cursor + 1, end).split(';')) {
          const colon = part.indexOf(':')
          if (colon > 0) decls.set(part.slice(0, colon).trim(), part.slice(colon + 1).trim())
        }
        blocks.push({ atRules: [...stack], selector: prelude, decls })
        cursor = end
      }
    } else if (ch === '}') {
      stack.pop()
      pending = ''
    } else {
      pending += ch
    }
    cursor++
  }
  return blocks
}

/** The declarations of the block with exactly this selector and at-rule chain; throws if none. */
export function findBlock(blocks: CssBlock[], selector: string, atRules: string[] = []): Map<string, string> {
  const found = blocks.find((b) => b.selector === selector && b.atRules.join('|') === atRules.join('|'))
  if (!found) throw new Error(`No block ${atRules.join(' ')} ${selector}`)
  return found.decls
}
