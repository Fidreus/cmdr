import { shownPath } from '#lib/path/grammar.js'
import { escapeHtml } from '#lib/tooltip/tooltip.js'

/**
 * A path an error sentence names, spelled the way this OS shows it and safe inside the
 * sentence's `<code>`: `shownPath` (a Windows local path with `\`; every other path as
 * is), then HTML-escaped. The engine sends every path in the app's wire spelling (`C:/x`),
 * so a path param that skips this shows `/` on Windows. A NAME param (no separator) stays
 * `escapeHtml` alone. Escapes become U+FFFD on the finished sentence
 * (`getUserFriendlyMessage`'s `withoutEscapes`).
 */
export function pathHtml(path: string): string {
  return escapeHtml(shownPath(path))
}
