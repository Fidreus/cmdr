/**
 * What a failed listing turns into: the error screen in place, the volume's own fallback
 * (a phone that left), the password prompt on top of the screen, or a walk up from a folder
 * that is gone. The order of the arms is the decision; each says why it stands where it does.
 *
 * The caller has checked that the event belongs to the load in flight. The probe's answer
 * is NOT re-checked against it (`listing-loader.ts`'s header); ❌ don't add a guard here.
 */
import { pathExistsChecked, type ListingErrorEvent } from '#lib/tauri-commands/index.js'
import { isAccessRefusal } from '#lib/error-messages/access-refusal.js'
import { getAppLogger } from '#lib/logging/logger.js'
import { resolveValidPath } from '../../navigation/path-resolution'
import type { ListingLoad } from '../types'
import type { ListingLoaderDeps } from './listing-loader-types'

const log = getAppLogger('fileExplorer')

type ListingReason = NonNullable<ListingErrorEvent['error']>['reason']['reason']

/** The reasons that say the place is there, so nothing asks whether it's gone. */
const ANSWERED_WITHOUT_A_PROBE: ReadonlySet<ListingReason> = new Set(['notConnected', 'archiveTooLarge', 'diskImage'])

export interface ListingErrorHost {
  pane: Pick<
    ListingLoaderDeps,
    | 'noteListingTop'
    | 'getIsMtpView'
    | 'onMtpFatalError'
    | 'onNeedsPassword'
    | 'getVolumeId'
    | 'getVolumePath'
    | 'getConnectionState'
  >
  /**
   * Shows the failed listing and records it in history so Cmd+[ goes
   * back one step, not two. The success path pushes via the
   * `onPathChange` call in `handleListingComplete`; without this an
   * error pane would be visible but absent from history, so Back
   * would skip over it. `pushPath` deduplicates same-path retries. The
   * error screen is what the pane shows now, so a later cancel returns here.
   */
  showInPane: () => void
  /** Ends the load with the message and no typed error, for a caller that takes the pane elsewhere. */
  endLoading: () => void
  /** Lists the same folder again. */
  relist: () => void
  navigateToFallback: (validPath: string | null) => void
}

export function settleListingError(payload: ListingErrorEvent, load: ListingLoad, host: ListingErrorHost): void {
  const { pane, showInPane, endLoading, relist, navigateToFallback } = host
  const { volumeId, path: loadPath } = load
  // The error screen's way up: a failed server top folder still says where `..` leads.
  pane.noteListingTop({ path: loadPath, parent: payload.topFolderParent })
  // One line per failed listing, with the typed reason, so a log says why.
  const reason = payload.error?.reason
  log.debug('Listing {listingId} on {volumeId} ended in error: {reason}', {
    listingId: payload.listingId,
    volumeId,
    reason: reason?.reason ?? 'untyped',
  })

  // Access refused (the OS, a share, a server, a phone): the folder IS there,
  // so this is final, like the two cases below. ❌ Never the existence probe:
  // a backend may not be able to stat a folder it may not read, and its "no"
  // walked the pane to the parent as if the folder were deleted (#1018).
  // Ahead of the MTP arm too: a phone refusing `Android/data` is still attached.
  if (isAccessRefusal(reason)) {
    log.info('Listing of {loadPath} refused access, showing it in place', { loadPath })
    showInPane()
    return
  }

  // For MTP volumes, trigger fallback on error (device likely disconnected)
  if (pane.getIsMtpView()) {
    endLoading()
    log.warn('MTP listing error, triggering fallback: {error}', {
      error: payload.message,
    })
    pane.onMtpFatalError?.(payload.message)
    return
  }

  // A locked container (a header-encrypted archive, a restic repo) needs
  // its password even to LIST it.
  // Raise the browse-time password prompt ON TOP of the fallback
  // error pane: on submit `retry` re-lists this same path (which now
  // succeeds); on cancel the prompt closes and the "This archive
  // needs a password" pane stays put (the user simply doesn't get in).
  //
  // ⚠️ Answered BEFORE the existence probe below, not inside it. That
  // probe resolves through the same archive volume, which can't say
  // whether an inner path exists without the password either (once it
  // answered "gone", and the walk-up took the pane back out of the
  // archive before anyone could be asked for the password). The typed
  // reason is definitive; ❌ don't make it wait on a probe that
  // cannot answer.
  if (reason?.reason === 'archiveNeedsPassword') {
    showInPane()
    pane.onNeedsPassword?.({
      volumeId: pane.getVolumeId(),
      path: loadPath,
      container: reason.container,
      wrongAttempt: reason.wrongAttempt,
      retry: relist,
    })
    return
  }

  // A phone or server nobody has connected yet: nothing was deleted, and the
  // existence probe below can only answer "couldn't tell" there, so it would
  // cost a round trip and end in this same refusal. Definitive, like the
  // password case above.
  // An archive past Cmdr's limits, or a disk image that can't be read, is there, and the probe resolves inside it, so it
  // would read the whole archive a second time before this screen could say so.
  if (reason !== undefined && ANSWERED_WITHOUT_A_PROBE.has(reason.reason)) {
    showInPane()
    return
  }

  // Check whether the path was deleted, and walk up, asking the volume THIS
  // load listed (`volumeId`, captured at the start), ❌ never a live read
  // here: without an id the backend asks the boot disk, which says "gone"
  // for every `adb://` or `sftp://` path. The checked variant keeps a
  // connection blip's "false" from reading as "deleted".
  void pathExistsChecked(loadPath, volumeId).then(({ data: exists, timedOut }) => {
    if (!exists && !timedOut) {
      void resolveValidPath(loadPath, {
        volumeRoot: pane.getVolumePath(),
        volumeId,
        connectionState: pane.getConnectionState(),
        // A root that doesn't answer in time is a slow drive, not a gone one:
        // stay on it and show this error, ❌ never `~` on another volume.
        keepSilentVolume: true,
      }).then((validPath) => {
        // ❗ A walk-up that lands back on the path that just failed (a
        // volume's own root, a silent one included) or nowhere at all has
        // nothing better to offer: navigating would re-list the same failure, forever.
        if (validPath === null || validPath === loadPath) {
          showInPane()
          return
        }
        log.info('Listing error for deleted path, navigating to valid parent: {loadPath}', { loadPath })
        navigateToFallback(validPath)
      })
    } else {
      // Path exists, or we couldn't tell: show the original listing error
      showInPane()
    }
  })
}
