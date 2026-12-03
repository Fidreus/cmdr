// "Go to path" (⌘G) commands: resolving typed input against a pane's base dir,
// and the persisted recent-paths list the dialog renders.

import { commands } from '#lib/ipc/bindings.js'
import { fromUserInput } from '#lib/path/grammar.js'
import { forwardIpc } from './ipc-types'

/**
 * Resolves a typed input against the focused pane's `baseDir`. Serves the live
 * as-you-type warning, the actual jump, and the clipboard-prefill check.
 * Passthrough apart from the wire form: on Windows a typed or pasted `C:\Users`
 * goes over as `C:/Users` (`fromUserInput`); elsewhere the text is untouched. The
 * caller switches on the typed `kind` discriminator.
 */
export function resolveGoToPath(input: string, baseDir: string) {
  return commands.resolveGoToPath(fromUserInput(input), baseDir)
}

/** Reads the persisted recent-path entries (newest first). */
export const getRecentPaths = forwardIpc(() => commands.getRecentPaths)

/**
 * Adds a recent-path entry. Dedupes by resolved path, moves the match to the
 * top, and trims to the fixed cap. Passthrough: the caller checks the typed
 * `Result` before refreshing its mirror.
 */
export const addRecentPath = forwardIpc(() => commands.addRecentPath)

/** Removes a recent-path entry by id. No-op when the id isn't present. */
export const removeRecentPath = forwardIpc(() => commands.removeRecentPath)
