/**
 * The filter field's text, Total Commander style: `*.txt;*.md | *.bak` takes the names that match
 * a pattern before the `|` and leaves out those after it. Patterns split on `;` or spaces; a
 * pattern holding either goes in double quotes (`"My file*"`). Matching is the backend's
 * (`crates/cmdr-sync/DETAILS.md` § Classification): whole-name `*` and `?`, case-insensitive.
 * Pure: text to `NameFilter` and back.
 */

import type { NameFilter } from '#lib/tauri-commands/sync.js'

/** Splits one half of the field into its patterns, keeping a quoted one whole. */
function patternsOf(text: string): string[] {
  const out: string[] = []
  let current = ''
  let quoted = false
  for (const char of text) {
    if (char === '"') {
      quoted = !quoted
      continue
    }
    if (!quoted && (char === ';' || /\s/.test(char))) {
      if (current !== '') out.push(current)
      current = ''
      continue
    }
    current += char
  }
  if (current !== '') out.push(current)
  return out
}

/** The field's text as the backend's filter. Empty text (or only `|`) filters nothing. */
export function parseNameFilter(text: string): NameFilter {
  const bar = text.indexOf('|')
  const include = patternsOf(bar === -1 ? text : text.slice(0, bar))
  const exclude = bar === -1 ? [] : patternsOf(text.slice(bar + 1))
  return { include, exclude }
}

function quoted(pattern: string): string {
  return /[\s;|]/.test(pattern) ? `"${pattern}"` : pattern
}

/** A filter back as the field's text, for a loaded profile. Round-trips `parseNameFilter`. */
export function formatNameFilter(filter: NameFilter | undefined): string {
  const include = (filter?.include ?? []).map(quoted).join(';')
  const exclude = (filter?.exclude ?? []).map(quoted).join(';')
  if (exclude === '') return include
  return include === '' ? `| ${exclude}` : `${include} | ${exclude}`
}

/** Whether two filters name the same patterns, in order. */
export function sameNameFilter(a: NameFilter | undefined, b: NameFilter | undefined): boolean {
  const same = (x: string[] | undefined, y: string[] | undefined): boolean => {
    const left = x ?? []
    const right = y ?? []
    return left.length === right.length && left.every((pattern, i) => pattern === right[i])
  }
  return same(a?.include, b?.include) && same(a?.exclude, b?.exclude)
}
