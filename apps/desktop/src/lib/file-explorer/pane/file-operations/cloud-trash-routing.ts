import { trashRoutingForPaths } from '#lib/tauri-commands/index.js'
import { getAppLogger } from '#lib/logging/logger.js'
import type { CloudOnlineOnlyExtent } from '#lib/file-operations/delete/delete-dialog-utils.js'
import type { TrashRouting } from '#lib/ipc/bindings.js'

const log = getAppLogger('fileExplorer')

/** What `cloudOnlineOnlyRouting` learned about a selection. */
interface CloudTrashAnswer {
  onlineOnly: CloudOnlineOnlyExtent | null
  folderMayHoldOnlineOnly: boolean
  /** Every item is in the trash already, so only a permanent delete is left. */
  alreadyInTrash: boolean
}

/**
 * Whether these items hold online-only content in a cloud-storage folder, which
 * makes a trash the wrong thing to run: macOS would download every evicted file
 * just to put it in a folder the person is about to empty.
 *
 * The recognition itself is the backend's (`crates/cmdr-operations/src/delete/cloud_trash.rs`):
 * it's all-or-nothing across the selection, it resolves symlinks first, and it's
 * deliberately narrow. ❌ Don't re-derive any of it here.
 *
 * `folderMayHoldOnlineOnly` says the answer isn't final: a selected FOLDER can't
 * carry the flag itself, so only the confirmation dialog's own scan walk can find
 * one inside. The dialog waits on that walk before it confirms.
 *
 * A question that can't be answered (the IPC threw, the backend timed out on a
 * hung mount) keeps the OS trash and its typed refusal.
 */
export async function cloudOnlineOnlyRouting(sourcePaths: string[]): Promise<CloudTrashAnswer> {
  try {
    const answer = await trashRoutingForPaths(sourcePaths)
    return {
      onlineOnly: ONLINE_ONLY_EXTENT_BY_ROUTING[answer.routing],
      folderMayHoldOnlineOnly: answer.folderMayHoldOnlineOnly,
      alreadyInTrash: answer.routing === 'permanentDeleteAlreadyInTrash',
    }
  } catch (error) {
    log.warn('trashRoutingForPaths threw, keeping the trash. error={error}', {
      error,
    })
    return NO_ONLINE_ONLY
  }
}

/** Exhaustive by construction: a new routing variant is a compile error here
 *  rather than a banner that silently stops appearing. */
const ONLINE_ONLY_EXTENT_BY_ROUTING: Record<TrashRouting, CloudOnlineOnlyExtent | null> = {
  trash: null,
  permanentDeleteAllOnlineOnly: 'all',
  permanentDeleteMixedOnlineOnly: 'mixed',
  permanentDeleteAlreadyInTrash: null,
}

/** What every "we couldn't ask" path answers: today's behavior, the OS trash. */
export const NO_ONLINE_ONLY = {
  onlineOnly: null,
  folderMayHoldOnlineOnly: false,
  alreadyInTrash: false,
} as const

/**
 * The mode the delete dialog opens in, and whether it offers the trash. `offersTrash` answers CAN the
 * source trash; online-only content and items already in the trash force a permanent delete on top, and
 * then it isn't asked.
 */
export function deleteModeFor(
  cloud: CloudTrashAnswer,
  { permanent, offersTrash }: { permanent: boolean; offersTrash: () => boolean },
): { isPermanent: boolean; supportsTrash: boolean } {
  const trashRuledOut = cloud.onlineOnly !== null || cloud.alreadyInTrash
  return { isPermanent: permanent || trashRuledOut, supportsTrash: !trashRuledOut && offersTrash() }
}
