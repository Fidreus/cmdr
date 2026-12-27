//! An edit's undo: the version kept from before the session goes back over the file, the way a save
//! does (`../save_back.rs`), so it can't replace a file nobody looked at either.
//!
//! The planner decides (`cmdr_operation_log`'s `rollback/edited_file.rs`): the file still has to be
//! what the last save left, or exactly the one the person was shown and gave up
//! (`Operations::undo_edit`, `undo_edit.rs`).

use std::sync::{Arc, Mutex};

use cmdr_fs::app_path::AppPath;
use cmdr_fs::app_path::app_text::read_on_volume;
use cmdr_fs::entry::FileEntry;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::volume::host::same_place::PlaceNow;
use cmdr_fs::volume::{LaneKey, Volume, VolumeError, VolumeId};
use cmdr_operation_log::query::get_operation;
use cmdr_operation_log::rollback::{ActRefusal, RollbackReport};
use cmdr_operation_log::store::{OperationRow, open_read_connection};
use cmdr_operation_log::types::{OpKind, OperationId, SkipReason};
use cmdr_operation_log::writer::OperationLogWriter;

use crate::archive_edit::say_if_unsure;
use crate::host::OperationVolumes;
use crate::manager::Footprint;
use crate::save_back::place::knowing_the_place;
use crate::save_back::{Placing, SaveLanded, SaveOutcome, SaveRefusal, turn_at_edited_file};
use crate::state::WriteOperationState;
use crate::transfer::original_look::OriginalLook;

/// Where the file an undo put back is noted for whoever asked for it.
pub(super) type Landed = Arc<Mutex<Option<SaveLanded>>>;

/// What an edit's undo needs beyond its journal row.
// DEFAULT-OK: a reversal of anything else, which never asks.
#[derive(Default)]
pub(crate) struct EditedFile {
    /// The edit being undone; `None` for every other reversal.
    op_id: Option<OperationId>,
    /// The changed file the person said may go.
    over: Option<OriginalLook>,
    landed: Landed,
}

impl EditedFile {
    pub(super) fn of(original: &OperationRow, over: Option<OriginalLook>, landed: Landed) -> Self {
        Self {
            op_id: (original.kind == OpKind::Edit).then(|| id_of(original)),
            over,
            landed,
        }
    }

    pub(super) fn may_replace(&self, live: &FileEntry) -> bool {
        self.over.is_some_and(|look| look.may_be(live))
    }

    /// The look at the file the planner read as `row`. A file inside a zip has more to it than its
    /// row says, so it's the one the person was shown, or a new one.
    async fn look_of(
        &self,
        volume: &Arc<dyn Volume>,
        path: &AppPath,
        row: &FileEntry,
    ) -> Result<OriginalLook, ActRefusal> {
        if !volume.routes_over_a_parent() {
            return Ok(OriginalLook::of(row));
        }
        if let Some(shown) = self.over.filter(|shown| shown.may_be(row)) {
            return Ok(shown);
        }
        let (look, _) = OriginalLook::at(&**volume, path).await.map_err(ActRefusal::Volume)?;
        look.may_be(row).then_some(look).ok_or(ActRefusal::NotTheCheckedItem)
    }

    /// Uploads the kept original over `over`, the file the planner just read.
    pub(super) async fn put_back(
        &self,
        state: &Arc<WriteOperationState>,
        volume_id: &VolumeId,
        volume: &Arc<dyn Volume>,
        path: &AppPath,
        over: &FileEntry,
    ) -> Result<(), ActRefusal> {
        let kept = match &self.op_id {
            Some(op_id) => state.scope().host().kept_originals().original_of(op_id).await,
            None => None,
        };
        let Some(kept) = kept else {
            return Err(ActRefusal::NoOriginal);
        };
        let look = self.look_of(volume, path, over).await?;
        // The drive a zip is on, where `volume` is the zip's own.
        let drive = state.volume(volume_id).unwrap_or_else(|| Arc::clone(volume));
        let placing = Placing {
            state,
            volume: &drive,
            volume_id,
            path,
            local: &kept,
            progress: None,
        };
        let failed = |why: &str| {
            ActRefusal::Volume(VolumeError::IoError {
                message: why.to_owned().into(),
                raw_os_error: None,
            })
        };
        // ❗ Here, once the undo holds the drive to its place (`held_volumes.rs`): the planner's read may be
        // another server's too, and only goes by a size and a date.
        if let Some(op_id) = &self.op_id
            && let Some(was) = state.scope().host().kept_originals().place_of(op_id)
        {
            match drive.place_now(Some(&was)).await.map_err(ActRefusal::Volume)? {
                PlaceNow::Same(_) => {}
                PlaceNow::Another(_) | PlaceNow::NotTold => return Err(failed("another place answers")),
            }
        }
        match knowing_the_place(&drive, Box::pin(placing.over(look)).await).await {
            SaveOutcome::Landed(landed) => {
                if let Some(op_id) = &self.op_id {
                    state
                        .scope()
                        .host()
                        .kept_originals()
                        .went_back(op_id, volume_id, &landed);
                }
                say_if_unsure(state, drive.as_ref(), path, landed.unsure);
                *self.landed.lock_ignore_poison() = Some(landed);
                Ok(())
            }
            SaveOutcome::OriginalChanged { .. } => Err(ActRefusal::NotTheCheckedItem),
            // It vanished between the host's answer and the read.
            SaveOutcome::Refused(SaveRefusal::SnapshotUnreadable) => Err(ActRefusal::NoOriginal),
            SaveOutcome::Refused(SaveRefusal::Gone | SaveRefusal::ZipGone) => {
                Err(ActRefusal::Volume(VolumeError::NotFound(path.wire().into_owned())))
            }
            // The run reads the stop off the operation, and records nothing for the file.
            SaveOutcome::Canceled => Err(ActRefusal::Volume(VolumeError::Cancelled(
                "the undo was stopped".into(),
            ))),
            SaveOutcome::ServerAway => Err(failed("the server is away")),
            SaveOutcome::Refused(why) => {
                log::info!(target: "operation_log", "undoing an edit was refused: {}", kind_of(&why));
                Err(failed("the server refused the original"))
            }
        }
    }
}

fn id_of(row: &OperationRow) -> OperationId {
    OperationId::from_wire(row.op_id.as_str())
}

/// `why` without the paths and server text it may carry.
fn kind_of(why: &SaveRefusal) -> &'static str {
    match why {
        SaveRefusal::NoPermission => "no permission",
        SaveRefusal::NoRoom => "no room",
        SaveRefusal::Gone => "gone",
        SaveRefusal::NotAFile => "not a file",
        SaveRefusal::LinkOutOfReach => "a link out of reach",
        SaveRefusal::AccessWouldChange => "its access would change",
        SaveRefusal::SnapshotUnreadable => "the original can't be read",
        SaveRefusal::ZipGone => "the zip is gone",
        SaveRefusal::ZipCantChange => "the zip can't be rewritten",
        SaveRefusal::NoLocalRoom => "no room on this computer",
        SaveRefusal::Other(_) => "another reason",
    }
}

/// The turn an undo of `edit` takes with its file's saves. `None` when its row can't be read, and
/// then it queues like any other reversal.
pub(super) fn turn_of(
    volumes: &dyn OperationVolumes,
    writer: &OperationLogWriter,
    edit: &OperationRow,
) -> Option<(LaneKey, Footprint)> {
    let conn = open_read_connection(writer.db_path()).ok()?;
    let detail = get_operation(&conn, &id_of(edit), 1, 0).ok()??;
    // ❗ As any volume's path: a phone's or a server's `/x` is no path of a Windows host's own, and
    // without its lane the undo would wait behind every transfer there.
    let path = read_on_volume(&detail.items.first()?.source_path).ok()?;
    Some(turn_at_edited_file(volumes, edit.source_volume_id.as_ref()?, &path))
}

/// An undo that found no original says so on the edit's entry, so nothing offers it again.
pub(super) async fn say_if_not_kept(ops: &crate::Operations, original: &OperationRow, report: &RollbackReport) {
    let gone = |skip: &cmdr_operation_log::rollback::SkipBreakdown| skip.reason == SkipReason::KeptOriginalGone;
    if original.kind != OpKind::Edit || !report.skips.iter().any(gone) {
        return;
    }
    let (log, op_id) = (ops.operation_log().clone(), id_of(original));
    let noting = ops
        .host()
        .runtime()
        .spawn_blocking(move || log.note_edit_original_gone(&op_id));
    // A log that can't take it leaves the offer up, and the next undo finds the same.
    let _ = noting.await;
}

#[cfg(test)]
#[path = "edited_file_tests.rs"]
mod tests;
