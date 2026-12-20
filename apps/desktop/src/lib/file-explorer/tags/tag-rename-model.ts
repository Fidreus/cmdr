/**
 * The rename dialog's rules, pure for Vitest: when a rename merges into a tag that already
 * exists, and the color the merged tag takes. Decision/Why (the target's color wins):
 * `crates/cmdr-fs/DETAILS.md` § "Finder tag names".
 */

import type { MessageKey } from '#lib/intl/keys.gen.js'
import type { TagRef } from '#lib/ipc/bindings.js'
import { tagKey } from './tag-editor-model'

/**
 * The color renamed tags take: the existing `to` tag's own color when `to` is a tag Cmdr or
 * Finder already knows (a merge), else `null`, which keeps each file's own color. A respell (the
 * same tag in another case or form) never merges.
 */
export function mergeColorFor(from: string, to: string, known: TagRef[]): number | null {
  const target = tagKey(to.trim())
  if (target === '' || target === tagKey(from)) return null
  return known.find((tag) => tagKey(tag.name) === target)?.color ?? null
}

/** The catalog key naming a Finder color index, `0` none. The seven reuse the right-click menu's names. */
export function tagColorNameKey(color: number): MessageKey {
  switch (color) {
    case 1:
      return 'menu.tag.gray'
    case 2:
      return 'menu.tag.green'
    case 3:
      return 'menu.tag.purple'
    case 4:
      return 'menu.tag.blue'
    case 5:
      return 'menu.tag.yellow'
    case 6:
      return 'menu.tag.red'
    case 7:
      return 'menu.tag.orange'
    default:
      return 'fileExplorer.tagEditor.colorNone'
  }
}
