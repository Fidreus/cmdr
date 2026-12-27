/**
 * Whether a pane's folder is the trash, or inside it: what's there can only be deleted for good, so the
 * menus grey "Move to trash" and no surface offers a move to the trash.
 *
 * Only the backend knows which folder a drive's trash is (`is_in_trash_folder`), and the menus read
 * their answer synchronously, so a folder is asked about once and `false` until the answer lands. F8
 * itself doesn't read this: it asks about the very items it acts on (`trashRoutingForPaths`).
 */

import { SvelteMap } from 'svelte/reactivity'
import { isInTrashFolder } from '#lib/tauri-commands/index.js'
import { getAppLogger } from '#lib/logging/logger.js'

const log = getAppLogger('fileExplorer')

const answers = new SvelteMap<string, boolean>()
/** Asked and not answered yet. Plain on purpose: nothing renders from it. */
// eslint-disable-next-line svelte/prefer-svelte-reactivity -- `isTrashFolder` adds to it while a `$derived` reads, where a write to a `SvelteSet` throws `state_unsafe_mutation`
const asking = new Set<string>()

/** macOS's names for a drive's trash: `~/.Trash`, `/Volumes/<name>/.Trashes/<uid>`. Every other folder costs no IPC. */
const MAY_BE_TRASH = /(^|\/)\.Trash(es)?(\/|$)/

/** Whether what's in the folder at `panePath` is in the trash. Reactive: `false` until the backend answers. */
export function isTrashFolder(panePath: string): boolean {
  if (!MAY_BE_TRASH.test(panePath)) return false
  const answer = answers.get(panePath)
  if (answer === undefined) void ask(panePath)
  return answer ?? false
}

async function ask(panePath: string): Promise<void> {
  if (asking.has(panePath)) return
  asking.add(panePath)
  try {
    answers.set(panePath, await isInTrashFolder(panePath))
  } catch (error) {
    log.warn("Couldn't tell whether the pane is in the trash: {error}", { error })
  } finally {
    asking.delete(panePath)
  }
}
