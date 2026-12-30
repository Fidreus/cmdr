/**
 * What "Copy the rest" and "Move the rest" say about the files the stopped job had brought already. The
 * engine counts them as skipped, but nobody chose that, so they read as "already there".
 */

import { formatInteger } from '#lib/intl/number-format.js'
import { tString } from '#lib/intl/messages.svelte.js'

/** The line of the done state, or none without any. */
export function broughtBeforeLines(files: number | undefined): string[] {
  return worded('fileOperations.transferProgress.doneBroughtBefore', files)
}

/** The sentence of the toast, or none without any. */
export function broughtBeforeSentences(files: number | undefined): string[] {
  return worded('transfer.broughtBefore', files)
}

function worded(
  key: 'fileOperations.transferProgress.doneBroughtBefore' | 'transfer.broughtBefore',
  files: number | undefined,
): string[] {
  if (files === undefined || files <= 0) return []
  return [tString(key, { count: files, countText: formatInteger(files) })]
}
