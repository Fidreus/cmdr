/**
 * Turns a drop into the transfer confirmation: the drop's side of the shared transfer entry seam
 * (`../pane/file-operations/transfer-entry.ts`), after the hit test, the verdict, and the operation
 * are settled (`drag-drop-controller.svelte.ts`).
 */

import {
  releasePromiseDrop,
  statPathsKinds,
  storedSpellings,
  type PathVolumeResolution,
} from '#lib/tauri-commands/index.js'
import { addToast } from '#lib/ui/toast/index.js'
import { retireNextStepToast } from '#lib/ui/toast/next-step-toast.js'
import type { createDialogState } from '../pane/dialogs/dialog-state.svelte'
import type { DuplicateFollowUp } from '../pane/file-operations/duplicate-rename'
import { operationStartIsBlocked } from '../pane/file-operations/operation-start-gate'
import {
  queuedForTransfer,
  type HeldPress,
  type PendingPressKeys,
  type WaitingPress,
} from '../pane/file-operations/pending-press-keys'
import { checkTransferDestinationGuard, sourceVolumeIdOrToast } from '../pane/file-operations/transfer-entry'
import {
  buildTransferPropsFromDroppedPaths,
  type TransferDialogPropsData,
} from '../pane/file-operations/transfer-operations'
import { passesHomeFolderGuard } from '../pane/navigate/home-folder-guard'
import type { VolumeInfo } from '../types'
import type { DragFileInfo, SelfDragIdentity } from './drag-drop'
import type { DropDestination } from './drop-destination'
import type { DropOperation } from './drop-operation'

/**
 * A drop never opens the rename editor, even when it duplicates one item in the
 * folder that item already lived in.
 *
 * A drag ends with the mouse, and pulling focus into a text field on
 * mouse-release is the wrong shape for a gesture the hand is still finishing.
 * Paste and F5 are the two that do; the reasoning per gesture lives in
 * `file-operations/transfer/DETAILS.md` § "One transfer entry seam".
 */
const DROP_DUPLICATE_FOLLOW_UP: DuplicateFollowUp = 'nothing'

export interface DropTransferDeps {
  dialogs: ReturnType<typeof createDialogState>
  /** Holds what the person presses between a drop and its dialog, as for F5. */
  pendingPressKeys: PendingPressKeys
  getVolumes: () => VolumeInfo[]
  resolvePathVolume: (path: string) => Promise<PathVolumeResolution>
}

export interface DropTransferRequest {
  /** The dropped paths, as the drop event carried them. */
  paths: string[]
  /** Captured at the drop: ❌ never read a pane or a tab again from here on. */
  destination: DropDestination
  operation: DropOperation
  /**
   * A self-drag's true source, recorded at drag start. Absent for another app's drop, and for a
   * self-drag whose recorded volume can't be dispatched against (`consumableSelfDragIdentity`).
   */
  identity?: SelfDragIdentity
  /** The pane whose selection the transfer works on, `null` when none does (`TransferDialogPropsData`). */
  sourcePaneSide?: 'left' | 'right' | null
  /** The drag's label named another folder or operation, so the person has to see where this one goes. */
  isOffLabel?: boolean
  /**
   * Files another app handed over into a drop folder (`promise-drop-controller.ts`). The dialog
   * shows `sourceDisplay` instead of the folder.
   */
  promised?: { dropId: string; sourceDisplay: string }
}

/** Each path's kind (`true` is a folder) as the pane noted it on the press, `null` for a row it hadn't loaded. */
function kindsSeen(paths: string[], fileInfos: DragFileInfo[] = []): (boolean | null)[] {
  const kinds = new Map(fileInfos.map((info) => [info.path, info.isDirectory]))
  return paths.map((path) => kinds.get(path) ?? null)
}

export function createDropTransfer(deps: DropTransferDeps) {
  const { dialogs, pendingPressKeys, getVolumes } = deps

  /**
   * Opens the transfer confirmation dialog for a drop.
   *
   * Runs the SHARED operation-start gate (`operationStartIsBlocked`) first: a drop
   * is one more way to start a file operation, so it's refused while a dialog is
   * on screen exactly as F5, paste, the native menu, and the MCP tools are. The
   * drag lifecycle has already been torn down by the time we get here, so the
   * refusal is the whole response: a toast, and no confirmation stacked under
   * what the user is reading.
   *
   * Then the SHARED destination guard (`checkTransferDestinationGuard`) —
   * the same chain F5/F6 and paste run — so dropping onto a read-only volume
   * shows the same "Read-only device" alert (a drop must hit the same read-only
   * guard F5 does) instead of silently opening a copy dialog that the backend
   * would later reject.
   *
   * Source identity (two paths):
   *
   * - **In-app self-drag** (`identity` set): the source volume id AND the
   *   source paths come from app state recorded at drag start — NOT from the
   *   pasteboard-derived `paths`. This is the only correct source for MTP, whose
   *   volume-relative paths (`/photos/sunset.jpg`) round-trip through wry's drop
   *   event looking exactly like local absolute paths, defeating the resolver.
   *   (Direct SMB paths are absolute `/Volumes/…` mount paths and would resolve
   *   either way; it takes this path for consistency.) The kinds are what the
   *   pane saw on the press. ❌ Never the local kind probe: a relative path can't
   *   be stat'd locally (it would either all-unknown or, worse, coincidentally
   *   stat a same-named local path).
   * - **External drop** (`identity` absent): the dropped `paths` are
   *   genuine local absolute paths from Finder et al. We resolve the REAL source
   *   volume via `resolveSourceVolumeId` (frontend longest-prefix, backend
   *   fallback, honest-unknown default) so an MTP→local / local→MTP drop stats
   *   the right volume and the dialog's byte/file/dir counters fill (a wrong
   *   source volume id makes the preview report zeros). The top-level kind probe
   *   (`statPathsKinds`) runs in one batched IPC so the dialog and completion
   *   toast report the real file/folder split; it degrades to all-unknown on a
   *   slow mount, so it never blocks the drop. Promised files take this path too:
   *   every refusal below lets their folder go, and a started copy owns it from
   *   there (`src-tauri/src/drop_in/CLAUDE.md`).
   */
  async function handleFileDrop(request: DropTransferRequest): Promise<void> {
    const opened = await pendingPressKeys.run({ byPerson: true, opens: 'transfer' }, (waiting) =>
      openDropTransfer(request, waiting),
    )
    if (!opened && request.promised) void releasePromiseDrop(request.promised.dropId)
  }

  /**
   * What the dialog gets on top of the transfer: what the person pressed since the drop, or a
   * promised drop's own facts. Promised files land whenever the other app is done, so a key
   * pressed then answers nothing here. Nor does it offer Extract: an operation per archive would
   * share one temp folder, which goes with the first that ends.
   */
  function dropExtras(held: HeldPress, promised: DropTransferRequest['promised']): Partial<TransferDialogPropsData> {
    return promised
      ? { sourceDisplay: promised.sourceDisplay, promiseDropId: promised.dropId, extractable: undefined }
      : queuedForTransfer(held)
  }

  /** The source as the transfer needs it: which volume, its spelling of each path, and each one's kind if known. `null` when
   *  the volume lookup broke down, which has said so. */
  async function resolveSource(
    request: DropTransferRequest,
  ): Promise<{ volumeId: string; paths: string[]; isDirectoryFlags?: (boolean | null)[] } | null> {
    // Trust the recorded identity wholesale: no resolver, and no local kind probe.
    if (request.identity) {
      const { sourceVolumeId, sourcePaths, fileInfos } = request.identity
      return { volumeId: sourceVolumeId, paths: sourcePaths, isDirectoryFlags: kindsSeen(sourcePaths, fileInfos) }
    }

    const volumeId = await sourceVolumeIdOrToast(request.paths, getVolumes(), deps.resolvePathVolume)
    if (volumeId === null) return null
    // Stat failed entirely: no flags, so the builder uses the approximate shape
    // rather than blocking the drop on it.
    const isDirectoryFlags = await statPathsKinds(request.paths).catch(() => undefined)
    // Finder spells the paths the way the macOS kernel mount does, which a
    // direct SMB connection may store another way. Asked once, here, so the
    // scan, the transfer, and its journal all carry the volume's own spelling.
    return { volumeId, paths: await storedSpellings(volumeId, request.paths), isDirectoryFlags }
  }

  /** {@link handleFileDrop}'s body. Returns whether the dialog opened. */
  async function openDropTransfer(request: DropTransferRequest, waiting: WaitingPress): Promise<boolean> {
    const { destination, operation } = request
    if ((request.identity?.sourcePaths ?? request.paths).length === 0) return false

    if (operationStartIsBlocked()) return false

    // The destination's path drives the archive kind-from-path check, so dropping ONTO a
    // tar or INTO an open one is refused up front.
    const guard = checkTransferDestinationGuard(destination.volumeId, getVolumes(), destination.path)
    if (!guard.ok) {
      if (guard.toast) addToast(guard.toast.message, { level: guard.toast.level, id: 'transfer-destination-refused' })
      else dialogs.showAlert(guard.alert.title, guard.alert.message)
      return false
    }

    const source = await resolveSource(request)
    if (!source) return false
    // A move of the person's own home folder (or a folder holding it) is refused in
    // place of its dialog, so no confirm UI ever shows for it (`home-folder-guard.ts`).
    if (
      operation === 'move' &&
      !(await passesHomeFolderGuard(dialogs, { sources: source.paths, volumeId: source.volumeId, action: 'move' }))
    ) {
      return false
    }
    // Before `goOn`, so keys pressed meanwhile are still held for this drop.
    const confirmDestination = request.isOffLabel === true || (await dialogs.mayCreateUnseen(destination))
    const pressed = waiting.goOn()
    if (!pressed) return false
    // An Enter typed blind would confirm the folder before anyone read which one it is, or that it's gone.
    const held = confirmDestination ? { ...pressed, key: undefined } : pressed

    retireNextStepToast('drop-refused')
    dialogs.showTransfer({
      ...buildTransferPropsFromDroppedPaths(
        operation,
        source.paths,
        destination.path,
        destination.pane,
        destination.volumeId,
        source.volumeId,
        source.isDirectoryFlags,
      ),
      sourcePaneSide: request.sourcePaneSide,
      confirmDestination,
      duplicateFollowUp: DROP_DUPLICATE_FOLLOW_UP,
      initiator: 'user',
      ...dropExtras(held, request.promised),
    })
    return true
  }

  return { handleFileDrop }
}
