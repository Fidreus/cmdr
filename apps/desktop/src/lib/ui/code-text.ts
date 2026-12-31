/**
 * Plain-string copy whose `backticked` parts are something to type or a name on disk (`cmdr mcp`,
 * `.git`): those get drawn as code, without the backticks. Inline it's `CodeText.svelte`, behind an
 * ⓘ it's `InfoTip`'s `text`.
 */

import { escapeHtml } from '#lib/tooltip/tooltip.js'

/** Every odd part stood between two backticks. A lone one stays as it's written. */
export function splitAtBackticks(text: string): string[] {
  return text.split(/`([^`]+)`/)
}

/** The text as HTML for a tooltip, everything in it escaped. */
export function codeTextHtml(text: string): string {
  return splitAtBackticks(text)
    .map((part, i) => (i % 2 === 1 ? `<code>${escapeHtml(part)}</code>` : escapeHtml(part)))
    .join('')
}
