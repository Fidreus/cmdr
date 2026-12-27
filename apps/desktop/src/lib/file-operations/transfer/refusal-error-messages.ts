/**
 * What Cmdr says when it won't start an operation because of WHAT was picked or WHERE it would
 * go: nothing was read or written, and each has a way out of its own. Composed like the rest of
 * `transfer-error-messages.ts`, which calls in here.
 */
import type { TransferOperationType, WriteOperationError } from '#lib/file-explorer/types.js'
import type { HomeFolderAction, HomeFolderRelation, MountedVolumeAction } from '#lib/ipc/bindings.js'
import { lastName } from '#lib/path/grammar.js'
import { escapeHtml } from '#lib/tooltip/tooltip.js'
import { pathHtml } from './path-html.js'
import { foldersNotWritableMessage } from './folders-not-writable-message'
import { liveShortcut, w, type FriendlyErrorMessage } from './transfer-error-catalog'

/** The message for one of these refusals, or `null` for any other error. */
export function refusalMessage(
  error: WriteOperationError,
  operationType: TransferOperationType,
): FriendlyErrorMessage | null {
  switch (error.type) {
    // Only what writes to a destination reaches this (never delete or trash). A move and a
    // compress have their own words; whatever else is a copy into the folder itself.
    case 'destination_inside_source': {
      const verb = operationType === 'move' || operationType === 'compress' ? operationType : 'copy'
      return {
        title: w(`destinationInsideSource.title.${verb}`),
        message: w(`destinationInsideSource.message.${verb}`),
        suggestion: w(`destinationInsideSource.suggestion.${verb}`),
      }
    }
    // A delete, an Overwrite, or a move that would have emptied a mounted drive:
    // named, because the mount can sit deep inside the folder, and it's what to
    // eject.
    case 'mounted_volume_inside':
      return mountedVolumeMessage(error.mountPoint, error.action)
    // The same words the delete dialog shows up front; this is the path for a start that
    // skipped the dialog, or a folder that changed after it.
    case 'folders_not_writable':
      return foldersNotWritableMessage(error, { stopped: true })
    // The person's own home folder, or a folder holding it. The same words the
    // delete dialog shows when it refuses up front (`DeleteDialog.svelte`); this is
    // the path for a start that skipped the dialog (MCP, an AI suggestion).
    case 'home_folder':
      return homeFolderMessage(error.path, error.relation, error.action)
    // Names given per item (an approved suggestion) that can't all be used. One
    // sentence per rule, since each has its own way out, and none varies by
    // operation: nothing started.
    case 'named_leaves_refused':
      return {
        title: w('namedLeavesRefused.title'),
        message: w(`namedLeavesRefused.message.${error.reason}`, { path: pathHtml(error.path) }),
        suggestion: w(`namedLeavesRefused.suggestion.${error.reason}`),
      }
    // Two files on a server that macOS lists under one name: every path reaches the same one,
    // so Cmdr touched neither (#2229). One sentence for every operation, since nothing started.
    // Its mirror at the destination: the name is taken by a file no path reaches. ❌ Never
    // `destinationExists`, which says to try again, and that meets the same file again (#2318).
    case 'shares_its_name':
    case 'name_out_of_reach': {
      const family = error.type === 'shares_its_name' ? 'sharesItsName' : 'nameOutOfReach'
      return {
        title: w(`${family}.title`),
        message: w(`${family}.message`, { name: escapeHtml(lastName(error.path)) }),
        suggestion: w(`${family}.suggestion`),
      }
    }
    case 'duplicate_source_names':
      // Two selected items carry one name, so they'd both want
      // `<destination>/<name>`. Refused before anything is written, and the
      // message names the name plus one of the two folders it came from, since
      // "you picked two things called invoices" is only actionable once the user
      // can see which two.
      return {
        title: w('duplicateSourceNames.title'),
        message: w('duplicateSourceNames.message', {
          name: escapeHtml(error.name),
          first: pathHtml(error.first),
          second: pathHtml(error.second),
        }),
        suggestion: w(`duplicateSourceNames.suggestion.${operationType}`),
      }
    // An item out of an archive headed onto that archive itself: landing it
    // would replace the archive it's read from, with everything else in it.
    // Refused before anything was read or written, so it names both and says
    // nothing changed. Only copy and move reach it.
    case 'lands_on_its_own_archive':
      return {
        title: w(`landsOnItsOwnArchive.title.${operationType}`),
        message: w(`landsOnItsOwnArchive.message.${operationType}`, {
          source: pathHtml(error.source),
          archive: pathHtml(error.archive),
        }),
        suggestion: w('landsOnItsOwnArchive.suggestion'),
      }
    default:
      return null
  }
}

/** Each action reads differently: a delete loses the files, a move or a rename
 *  leaves macOS looking for the account in the wrong place. */
const HOME_FOLDER_FAMILY: Record<HomeFolderAction, string> = {
  delete: 'homeFolder',
  move: 'homeFolderMove',
  rename: 'homeFolderRename',
}

/** The home-folder refusal's copy, shared by the error dialog and the delete
 *  dialog's backstop refusal. `path` lands inside `<code>`, escaped. */
export function homeFolderMessage(
  path: string,
  relation: HomeFolderRelation,
  action: HomeFolderAction,
): FriendlyErrorMessage {
  const family = HOME_FOLDER_FAMILY[action]
  return {
    title: w(`${family}.title`),
    message: w(`${family}.message.${relation}`, { path: pathHtml(path) }),
    suggestion: homeFolderSuggestion(family, relation),
  }
}

/** Renaming the home folder itself jokes about the rename key, so it names the live one. */
function homeFolderSuggestion(family: string, relation: HomeFolderRelation): string {
  if (family !== 'homeFolderRename' || relation !== 'isHome') return w(`${family}.suggestion.${relation}`)
  const renameKey = liveShortcut('file.rename')
  return renameKey === undefined
    ? w('homeFolderRename.suggestion.isHomeWithoutKey')
    : w('homeFolderRename.suggestion.isHomeWithKey', { renameKey })
}

/**
 * The mounted-drive refusal's wording, by what the operation would have done to
 * the drive (`action`, set by the refusing site): a delete walking into it, an
 * Overwrite replacing the folder holding it, or a move onto another drive
 * carrying its files off. A move can refuse either of the last two, so the
 * operation type can't pick.
 */
function mountedVolumeMessage(mountPoint: string, action: MountedVolumeAction): FriendlyErrorMessage {
  return {
    title: w('mountedVolumeInside.title'),
    message: w(`mountedVolumeInside.message.${action}`, { mountPoint: pathHtml(mountPoint) }),
    suggestion: w(`mountedVolumeInside.suggestion.${action}`),
  }
}
