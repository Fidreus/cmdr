/**
 * What a finished Change attributes operation says: how many items changed (folders included),
 * then one sentence per reason something stayed as it was, from the engine's typed tally
 * (`AttributeSkips`). Shared by the completion toast and the progress dialog's done state, so
 * both say the same. Pure, so each sentence is pinned by a test.
 */

import { tString } from '#lib/intl/messages.svelte.js'
import { formatInteger } from '#lib/intl/number-format.js'
import { joinSentences } from '#lib/intl/sentence-join.js'
import type { MessageKey } from '#lib/intl/keys.gen.js'
import type { AttributeSkips } from '#lib/ipc/bindings.js'

/** Each reason's sentence, in the order they're said: the person's own items first, then the
 *  places the walk didn't go, then the rare ones. Exhaustive, so a new reason can't go unsaid. */
const SKIP_KEYS: Record<keyof AttributeSkips, MessageKey> = {
  notOwner: 'fileOperations.attributes.skipped.notOwner',
  locked: 'fileOperations.attributes.skipped.locked',
  noAccess: 'fileOperations.attributes.skipped.noAccess',
  readOnlyVolume: 'fileOperations.attributes.skipped.readOnlyVolume',
  unavailable: 'fileOperations.attributes.skipped.unavailable',
  link: 'fileOperations.attributes.skipped.link',
  otherDrive: 'fileOperations.attributes.skipped.otherDrive',
  unreadable: 'fileOperations.attributes.skipped.unreadable',
  vanished: 'fileOperations.attributes.skipped.vanished',
  notFullyApplied: 'fileOperations.attributes.skipped.notFullyApplied',
  other: 'fileOperations.attributes.skipped.other',
}

/** One sentence per reason that counted anything; none without skips. */
export function attributeSkipSentences(skips: AttributeSkips | null | undefined): string[] {
  if (!skips) return []
  const sentences: string[] = []
  for (const [reason, key] of Object.entries(SKIP_KEYS) as [keyof AttributeSkips, MessageKey][]) {
    const count = skips[reason]
    if (count > 0) sentences.push(tString(key, { count, countText: formatInteger(count) }))
  }
  return sentences
}

/** The completion's counts, as the engine sends them. */
export interface AttributesCompletion {
  /** Items handled, folders included (changed, already right, or skipped). */
  filesProcessed: number
  /** Of those, items left as they were. */
  filesSkipped: number
  attributeSkips: AttributeSkips | null | undefined
}

/** "Changed the attributes of 3 items. You don’t own 2 of these, …": the whole outcome. */
export function attributesOutcome({ filesProcessed, filesSkipped, attributeSkips }: AttributesCompletion): string {
  const changed = Math.max(0, filesProcessed - filesSkipped)
  const count = tString('fileOperations.attributes.changedCount', {
    count: changed,
    countText: formatInteger(changed),
  })
  return joinSentences([count, ...attributeSkipSentences(attributeSkips)])
}
