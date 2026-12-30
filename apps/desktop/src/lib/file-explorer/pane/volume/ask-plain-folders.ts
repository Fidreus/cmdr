import { isPlainFolder } from '#lib/tauri-commands/index.js'
import { hasSupportedArchiveExtension } from './archive-paths'
import { rememberPlainFolder } from './plain-folders.svelte'
import { RESTIC_VIEW_FOLDER_NAME } from '../../restic/path-detection'

/**
 * Every folder `path` goes through whose NAME says that something other than its drive serves it,
 * an archive or a restic snapshot view, from the left, as paths. What's known already is among them.
 */
function foldersNamedLikeARoute(path: string): string[] {
  // eslint-disable-next-line cmdr/no-raw-path-arithmetic -- routed boundaries are folder NAMES; a drive or share root's first component is none
  const segments = path.split('/')
  return segments.flatMap((name, index) =>
    name === RESTIC_VIEW_FOLDER_NAME || hasSupportedArchiveExtension(name)
      ? [segments.slice(0, index + 1).join('/')]
      : [],
  )
}

/**
 * Asks the backend whether the folders `path` goes through that are named like an archive or a
 * snapshot view are real folders, which take writes. From the left up to the first that isn't:
 * what's below that one is its own. The listing loader calls it on every load and doesn't wait:
 * until an answer lands the pane takes no writes, the safe side.
 */
export async function askAboutPlainFolders(volumeId: string, path: string): Promise<void> {
  for (const folder of foldersNamedLikeARoute(path)) {
    try {
      const isPlain = await isPlainFolder(volumeId, folder)
      rememberPlainFolder(folder, isPlain)
      if (!isPlain) return
    } catch {
      // No answer: the last one stands.
      return
    }
  }
}
