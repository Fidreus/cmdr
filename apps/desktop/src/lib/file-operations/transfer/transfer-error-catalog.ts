/**
 * The `errors.write.*` catalog lookup the transfer error copy is built from, shared
 * by `transfer-error-messages.ts` and its split-out siblings. A RAW lookup through
 * `getMessage()`, never ICU `t()`: these values carry interpolated paths and HTML
 * escaping that collide with ICU's grammar (`#lib/error-messages/CLAUDE.md`).
 */
import { getMessage } from '#lib/intl/messages.svelte.js'
import type { MessageKey } from '#lib/intl/keys.gen.js'

/** Substitutes `{token}` placeholders in a catalog value with runtime strings. */
function interpolate(template: string, params: Record<string, string> = {}): string {
  let out = template
  for (const [name, value] of Object.entries(params)) {
    out = out.replaceAll(`{${name}}`, value)
  }
  return out
}

/**
 * Raw catalog lookup for an `errors.write.*` key (no ICU). A string param replaces its `{token}`; a NUMBER param is the
 * raw count behind the value's `{name, plural, …}` block, which `getMessage()` resolves (`#lib/intl` § Raw plurals).
 */
export function w(key: string, params?: Record<string, string | number>): string {
  const strings: Record<string, string> = {}
  const counts: Record<string, number> = {}
  for (const [name, value] of Object.entries(params ?? {})) {
    if (typeof value === 'number') counts[name] = value
    else strings[name] = value
  }
  return interpolate(getMessage(`errors.write.${key}` as MessageKey, counts), strings)
}

export interface FriendlyErrorMessage {
  /** Short title for the error */
  title: string
  /** Main explanation of what happened */
  message: string
  /** Suggestion for what the user can do */
  suggestion: string
}
