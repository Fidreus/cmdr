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

/** How long an earlier yes stands while a new answer is out. */
export const ANSWER_PATIENCE_MS = 2_000

/** The newest ask per folder that's still out. Only that one may record what it hears. */
const newestAsks = new Map<string, symbol>()

/**
 * Asks about one folder and records the answer.
 *
 * ❗ An earlier yes lets writes in, and an archive may have taken the folder's place since. So a yes
 * that a newer ask outran is not recorded, and a lost or slow answer takes the earlier yes back. A
 * slow one still counts once it lands.
 */
async function askAboutOne(volumeId: string, folder: string): Promise<boolean> {
  const ask = Symbol(folder)
  newestAsks.set(folder, ask)
  const record = (isPlain: boolean) => {
    if (newestAsks.get(folder) === ask) rememberPlainFolder(folder, isPlain)
  }
  const patience = setTimeout(() => {
    record(false)
  }, ANSWER_PATIENCE_MS)
  try {
    const isPlain = await isPlainFolder(volumeId, folder)
    record(isPlain)
    return isPlain
  } catch {
    record(false)
    return false
  } finally {
    clearTimeout(patience)
    if (newestAsks.get(folder) === ask) newestAsks.delete(folder)
  }
}

/**
 * Asks the backend whether the folders `path` goes through that are named like an archive or a
 * snapshot view are real folders, which take writes. From the left up to the first that isn't:
 * what's below that one is its own. The listing loader calls it on every load and doesn't wait:
 * until a first answer lands the pane takes no writes, the safe side.
 */
export async function askAboutPlainFolders(volumeId: string, path: string): Promise<void> {
  for (const folder of foldersNamedLikeARoute(path)) {
    if (!(await askAboutOne(volumeId, folder))) return
  }
}
