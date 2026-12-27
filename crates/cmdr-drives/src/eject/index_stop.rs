//! Stopping a drive's index before its unmount: the one point where letting go is still safe.

use std::sync::Arc;

use cmdr_fs::volume::VolumeId;
use cmdr_index::Index;

use super::{EjectError, EjectStep, INDEX_STOP_DEADLINE, IndexStopped, deadlines};
use crate::drive_release::DriveRelease;

/// Stop the volume's index (if any) BEFORE running the unmount/eject.
///
/// This is the ONE reliable wedge-safe point: releasing the FSEvents watcher +
/// open SQLite handles while the filesystem is still healthy is the only thing that
/// keeps an open stream/handle from wedging a FSKit (`msdos`) unmount (see
/// `crates/cmdr-index/src/indexing/transports/DETAILS.md` § "Unmount/eject lifecycle"
/// and the 2026-07-15 kernel panic). The ordering is unconditional: the index stop is awaited to completion,
/// then the unmount runs. ❗ The stop runs under [`deadlines::INDEX_STOP_DEADLINE`],
/// and any stop that can't say the index let go of the volume (it didn't finish,
/// the index was still releasing, or the stop panicked) answers WITHOUT running the
/// unmount: an index that may still hold the volume must never meet one.
/// `stop_index` and `unmount` are parameters so the ordering and the stall can be
/// asserted in a test without a real volume or `diskutil`. No-op stop for an
/// unindexed volume.
pub(super) async fn stop_index_then_unmount<S, F, Fut>(
    volume_id: &VolumeId,
    stop_index: S,
    unmount: F,
) -> Result<(), EjectError>
where
    S: Future<Output = Result<(), EjectError>> + Send + 'static,
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<(), EjectError>>,
{
    deadlines::within_deadline(EjectStep::IndexStop, volume_id, INDEX_STOP_DEADLINE, stop_index).await??;
    unmount().await
}

/// The index stop an eject runs: the drive's own index, waiting for it to let go
/// of the drive for as long as the eject waits for the stop.
pub(super) fn stop_removable_index(
    index: fn() -> &'static Index,
) -> impl Fn(&VolumeId) -> cmdr_index::RemovableStop + Send + Sync + 'static {
    move |volume_id| index().stop_removable_volume(volume_id, INDEX_STOP_DEADLINE)
}

/// Stop `volume_id`'s index through the drive-release gate, awaited so the stop
/// COMPLETES before the caller unmounts.
pub(super) async fn stop_index_blocking(
    gate: DriveRelease,
    volume_id: VolumeId,
    stop: impl Fn(&VolumeId) -> cmdr_index::RemovableStop + Send + Sync + 'static,
) -> Result<(), EjectError> {
    let late_volume_id = volume_id.clone();
    let stopped = stop_indexes_blocking(gate, vec![volume_id], stop, move |late| {
        log::info!(
            target: "eject",
            "the index for {late_volume_id} answered after the eject stopped waiting: {:?}",
            late.outcome
        );
    })
    .await;
    match stopped {
        IndexStopped::LetGo(_) => Ok(()),
        IndexStopped::Refused { error, .. } => Err(error),
    }
}

/// Stop every volume of the drive through the drive-release gate, all under one
/// deadline, awaited so the stops COMPLETE before the caller unmounts. Per volume the
/// gate moves its epoch, waits for a start in flight (a person's enable still probing
/// the drive) to return, then runs `stop`, all inside
/// [`deadlines::INDEX_STOP_DEADLINE`]. It blocks for that long at most, so it runs on
/// the blocking pool.
///
/// Only a `LocalExternal` index is stopped here: it's the one carrying an FSEvents
/// watcher + open SQLite handles that can wedge a FSKit (`msdos`) unmount, and it's
/// the kind whose DB stays usable via a later reconcile. SMB/MTP indexes tear down
/// through their own disconnect paths and stay registered (Stale, offline-browsable)
/// across an eject, so this must not remove them. No-op for a non-`LocalExternal` or
/// unindexed volume. `stop` and `record_late` are parameters so a test can hand in an
/// answer and a flight can hand a late release back to the gate.
pub(super) async fn stop_indexes_blocking(
    gate: DriveRelease,
    volume_ids: Vec<VolumeId>,
    stop: impl Fn(&VolumeId) -> cmdr_index::RemovableStop + Send + Sync + 'static,
    record_late: impl Fn(crate::drive_release::LateRelease) + Send + Sync + 'static,
) -> IndexStopped {
    let asked = volume_ids.join(", ");
    let released =
        tokio::task::spawn_blocking(move || release_for_unmount(&gate, &volume_ids, stop, record_late)).await;
    match released {
        Ok(stopped) => stopped,
        Err(join_err) => {
            log::warn!(target: "eject", "index-stop task for {asked} failed to join: {join_err}; leaving the drive mounted");
            IndexStopped::Refused {
                release: None,
                error: EjectError::Unexpected {
                    detail: format!("{}: {join_err}", EjectStep::IndexStop),
                },
            }
        }
    }
}

/// [`stop_indexes_blocking`]'s work on the caller's thread, through `gate`: every volume's stop
/// under the one [`INDEX_STOP_DEADLINE`], and what that means for the unmount. Blocks for up to
/// the deadline.
pub(super) fn release_for_unmount(
    gate: &DriveRelease,
    volume_ids: &[VolumeId],
    stop: impl Fn(&VolumeId) -> cmdr_index::RemovableStop + Send + Sync + 'static,
    record_late: impl Fn(crate::drive_release::LateRelease) + Send + Sync + 'static,
) -> IndexStopped {
    use crate::drive_release::VolumeRelease;
    use std::sync::atomic::{AtomicBool, Ordering};

    // The gate reads a stop that panicked as still releasing; this remembers the
    // panic so the answer can say nobody knows how the stop ended.
    let panicked = Arc::new(AtomicBool::new(false));
    let guarded_stop = {
        let panicked = Arc::clone(&panicked);
        move |id: &VolumeId| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| stop(id))).unwrap_or_else(|_| {
                panicked.store(true, Ordering::SeqCst);
                cmdr_index::RemovableStop::StillReleasing
            })
        }
    };
    let deadline = std::time::Instant::now() + INDEX_STOP_DEADLINE;
    let release = gate.release(volume_ids, deadline, guarded_stop, record_late);
    let stuck: Vec<&str> = release
        .volumes
        .iter()
        .filter(|volume| volume.outcome == VolumeRelease::StillReleasing)
        .map(|volume| volume.volume_id.as_str())
        .collect();
    if stuck.is_empty() {
        return IndexStopped::LetGo(release);
    }
    // A stop that panicked says nothing about whether the index let go. ❌ Never read
    // either one as done.
    let error = if panicked.load(Ordering::SeqCst) {
        log::warn!(target: "eject", "the index stop for {stuck:?} ended without an answer; leaving the drive mounted");
        EjectError::Unexpected {
            detail: format!("{}: the stop ended without an answer", EjectStep::IndexStop),
        }
    } else {
        log::warn!(
            target: "eject",
            "the index for {stuck:?} was still letting go of the drive when its stop ran out of time; leaving it mounted"
        );
        EjectError::NotResponding {
            step: EjectStep::IndexStop,
        }
    };
    IndexStopped::Refused {
        release: Some(release),
        error,
    }
}
