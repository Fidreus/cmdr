//! An instant op (rename, new folder, new file) whose share drops under its
//! one volume call waits for the share instead of failing, then settles what
//! the call did from what the volume shows (#571).
//!
//! **Why it can't just fail.** A NAS that drops its session for a few seconds
//! (a router restart, disks waking) failed a rename or a new folder at once,
//! and when the drop cut off the reply, the person read a failure for a change
//! that had landed. A copy or move on the same share waits the outage out
//! (`transfer/DETAILS.md` § "Waiting out a volume that went away"); this is
//! the same wait for the one call an instant op makes.
//!
//! **How.** The call runs through `transfer/cut_off_call.rs`: a refusal ends it
//! with that answer, a cut-off waits (`transfer/volume_outage.rs`: the
//! 15-minute budget, the lane's shared record, Cancel, and Pause, all read
//! from the op's own state), then one look settles it:
//!
//! - **A rename**: `transfer::volume::rename_settled`, the move's own look.
//!   Source gone and something at the destination is the rename landing;
//!   anything else runs it again, which the volume's `force = false` refusals
//!   make safe, and a forced rename was asked to replace the destination anyway.
//! - **A new folder**: a folder at the name is ours (the name was free when the
//!   create placed it, `look_alike::place_new_entry`); nothing there runs it
//!   again; anything else holds the name, and reads as taken.
//! - **A new file**: an empty file at the name is ours; nothing there runs it
//!   again; anything else holds the name, and reads as taken.
//!
//! **The op's state.** An instant op has no driver, so its state exists for
//! this wait alone: registered for the op's duration (`manager::run_instant`),
//! so the queue row's Cancel and Pause, and the quit's stop, reach the wait.
//! A wait the person cancels reads as [`VolumeError::Cancelled`]; one that
//! gives up keeps the call's own transport error, the same answer a drop gave
//! before.
//!
//! **Saying so.** No transfer probe speaks for an instant op, so the managed
//! op hands an [`OutageAnnounce`]: the wait's start goes out as a
//! `write-progress` (phase `InstantChange`, activity `Reconnecting` with the
//! volume's name), and so does its end, with no activity. The queue row and
//! the new-entry dialog read the wait from there; the dialog finds the op by
//! the id the `StillRunning` reply carries (`mutation_reply.rs`).
//!
//! **Not covered.** The reads before the call (a rename target's look-alike
//! listing, a new entry's placement) when no pane answers them, and Paste as
//! file (`create_numbered.rs`): it claims a numbered name by the create's own
//! refusal, with no free-name check first, so a file of its size at the name
//! after a drop proves nothing.

use cmdr_fs::app_path::AppPath;
use cmdr_operation_log::types::OperationId;
use std::sync::Arc;

use super::created_kind::CreatedKind;
use super::event_sinks::OperationEventSink;
use super::state::WriteOperationState;
use super::transfer::cut_off_call::{CutOff, Settled, ride_out_drops};
use super::transfer::volume::rename_settled;
use super::transfer::volume_outage::{OutageAnnounce, OutageEnd, cancelled};
use super::types::WriteOperationType;
use cmdr_fs::volume::{EntryKind, Volume, VolumeError};

/// What a managed instant op waits out a dropped share with: its own state, and
/// where it says it's waiting (`None` with no sink to say it on).
pub(crate) struct InstantWait<'a> {
    pub(crate) state: &'a Arc<WriteOperationState>,
    pub(crate) announce: Option<&'a OutageAnnounce<'a>>,
}

/// Where the instant op `operation_id` announces a wait: `events`, when the
/// engine has a sink.
pub(crate) fn instant_announce<'a>(
    events: Option<&'a dyn OperationEventSink>,
    operation_id: &'a OperationId,
    operation_type: WriteOperationType,
) -> Option<OutageAnnounce<'a>> {
    events.map(|sink| OutageAnnounce {
        sink,
        operation_id,
        operation_type,
    })
}

/// Renames `from` onto `to` on `volume`, riding out a dropped session;
/// `announce` hears each wait (module docs).
pub(crate) async fn rename_riding_out_drops(
    state: &Arc<WriteOperationState>,
    announce: Option<&OutageAnnounce<'_>>,
    volume: &Arc<dyn Volume>,
    from: &AppPath,
    to: &AppPath,
    force: bool,
) -> Result<(), VolumeError> {
    let ridden = ride_out_drops(
        state,
        volume,
        announce,
        || volume.rename(from, to, force),
        || rename_settled(volume.as_ref(), from, to),
    )
    .await;
    ridden.map_err(reported)
}

/// Makes the new `kind` at `path` on `volume`, riding out a dropped session;
/// `announce` hears each wait (module docs).
pub(crate) async fn create_riding_out_drops(
    state: &Arc<WriteOperationState>,
    announce: Option<&OutageAnnounce<'_>>,
    volume: &Arc<dyn Volume>,
    path: &AppPath,
    kind: CreatedKind,
) -> Result<(), VolumeError> {
    let ridden = ride_out_drops(
        state,
        volume,
        announce,
        || kind.make(volume.as_ref(), path),
        || create_settled(volume.as_ref(), path, kind),
    )
    .await;
    ridden.map_err(reported)
}

/// What a create of `kind` at `path` the transport cut off shows: see the module
/// docs. A taken name answers `AlreadyExists`, the refusal a second run would
/// have met.
async fn create_settled(volume: &dyn Volume, path: &AppPath, kind: CreatedKind) -> Result<Settled, VolumeError> {
    let entry = match volume.get_metadata(path).await {
        Ok(entry) => entry,
        Err(VolumeError::NotFound(_)) => return Ok(Settled::RunAgain),
        Err(error) => return Err(error),
    };
    let ours = match kind {
        CreatedKind::Folder => EntryKind::of(&entry) == EntryKind::Directory,
        CreatedKind::EmptyFile => EntryKind::of(&entry) == EntryKind::File && entry.size.unwrap_or(0) == 0,
    };
    if ours {
        Ok(Settled::Landed)
    } else {
        Err(VolumeError::AlreadyExists(crate::transfer::volume::failed_path_text(
            path,
        )))
    }
}

/// The error an instant op reports for a call that didn't land: a cancelled
/// wait as the cancel it is, everything else as the volume answered.
fn reported(cut_off: CutOff) -> VolumeError {
    match cut_off.ended {
        OutageEnd::Cancelled => cancelled(),
        _ => cut_off.error,
    }
}

#[cfg(test)]
#[path = "instant_outage_tests.rs"]
mod tests;
