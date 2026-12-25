/**
 * Where the destination box's selection goes when the operation's own key is pressed again in the
 * transfer dialog: the whole path, the last name without its extension, that name with it.
 * Pure: `operation-keys.ts` reads the input and writes the answer back. `DETAILS.md` § "The
 * operation keys inside the dialog".
 */

import type { TextRange } from '#lib/file-explorer/rename/rename-selection.js'
import { hostPathFlavor, rootOf, typedSeparators, type PathFlavor } from '#lib/path/grammar.js'
import { fileExtension, nameKindByName, type NameKind } from '#lib/utils/file-extension.js'

/**
 * What the box's last name is: a file (an archive included), a folder or macOS package going by its
 * own name, or the folder several items land in, whose dots are always part of the name.
 */
export type LastNameIs = 'file' | 'directory' | 'targetFolder'

export interface DestinationText {
  value: string
  lastNameIs: LastNameIs
  /** The host's when omitted: only on Windows does a typed `\` separate. */
  flavor?: PathFlavor
}

/** The last name in the box, trailing separators left out, or `null` when it holds only a root (or nothing). */
function lastName({ value, flavor = hostPathFlavor() }: DestinationText): TextRange | null {
  // Same length as `value`, so its offsets are the input's.
  const path = typedSeparators(value, flavor)
  let end = path.length
  while (end > 0 && path[end - 1] === '/') end--
  let start = end
  while (start > 0 && path[start - 1] !== '/') start--
  const namesFrom = rootOf(path, flavor)?.length ?? 0
  return start < end && start >= namesFrom ? { start, end } : null
}

function kindOf(name: string, { value, lastNameIs }: DestinationText, end: number): NameKind {
  // A trailing separator means "into this folder", so the name is a folder's whatever is copied.
  if (lastNameIs === 'targetFolder' || end < value.length) return 'folder'
  return nameKindByName(name, lastNameIs === 'directory')
}

/** The last name without its extension, or `null` when there's no name. */
function bareName(text: DestinationText): TextRange | null {
  const name = lastName(text)
  if (name === null) return null
  const spelled = text.value.slice(name.start, name.end)
  const extension = fileExtension(spelled, kindOf(spelled, text, name.end))
  return extension ? { start: name.start, end: name.end - extension.length - 1 } : name
}

const isSame = (a: TextRange, b: TextRange): boolean => a.start === b.start && a.end === b.end

/** The cycle, in order, with the empty and repeated steps left out. */
export function destinationStages(text: DestinationText): TextRange[] {
  const stages: TextRange[] = []
  for (const range of [{ start: 0, end: text.value.length }, bareName(text), lastName(text)]) {
    if (range === null || range.start === range.end) continue
    if (!stages.some((kept) => isSame(kept, range))) stages.push(range)
  }
  return stages
}

/** What a jump to the name selects: it without its extension, or the whole text when it holds no name. */
export function nameSelection(text: DestinationText): TextRange {
  return bareName(text) ?? { start: 0, end: text.value.length }
}

/** The stage after the one `current` is, or the bare name when it's none of them. */
export function nextDestinationSelection(text: DestinationText, current: TextRange): TextRange {
  const stages = destinationStages(text)
  const at = stages.findIndex((stage) => isSame(stage, current))
  return at === -1 ? nameSelection(text) : stages[(at + 1) % stages.length]
}
