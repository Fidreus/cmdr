//! What a read of the server's file and the write engine's outcomes mean to the session.

use cmdr_operation_log::writer::EditRecorded;
use cmdr_operations::{OriginalLook, SaveOutcome, SaveRefusal};
use cmdr_remote_edit::{CopyTrouble, Refusal, RemoteFile, UploadAnswer};

use super::super::LOG_TARGET;
use super::super::host::fresh_log_entry;
use super::super::server::NotRead;
use super::super::wire::RemoteEditNotOpened;

pub(super) fn refusal_of(why: NotRead) -> Refusal {
    match why {
        Some(RemoteEditNotOpened::Gone) => Refusal::Gone,
        Some(RemoteEditNotOpened::NoPermission) => Refusal::NoPermission,
        Some(RemoteEditNotOpened::NoLocalRoom) => Refusal::Copy(CopyTrouble::NoLocalRoom),
        _ => Refusal::Other,
    }
}

/// What the write engine's answer means to the session.
pub(super) fn answer_of(outcome: SaveOutcome, file: &RemoteFile, is_new_file: bool) -> UploadAnswer<OriginalLook> {
    match outcome {
        SaveOutcome::Landed(landed) if is_new_file => UploadAnswer::LandedBeside {
            file: RemoteFile {
                volume: file.volume.clone(),
                path: landed.path.wire().into_owned(),
            },
            log_entry: fresh_log_entry(),
            look: landed.look,
            owner_changed: landed.owner_changed,
            attributes_unsure: landed.unsure.any(),
        },
        SaveOutcome::Landed(landed) => UploadAnswer::Landed {
            look: landed.look,
            owner_changed: landed.owner_changed,
            attributes_unsure: landed.unsure.any(),
            next_entry: matches!(
                landed.entry,
                Some(EditRecorded::RolledBack | EditRecorded::AlreadyRolledBack)
            )
            .then(fresh_log_entry),
        },
        SaveOutcome::OriginalChanged { now: Some(server) } => {
            // Else a log shows an upload that starts and nothing after it.
            log::info!(target: LOG_TARGET, "a save back didn't land: the file isn't the one last read or written");
            UploadAnswer::OriginalChanged { server }
        }
        // Nothing was written, and nothing is known to ask about. "Try again" looks once more.
        SaveOutcome::OriginalChanged { now: None } => UploadAnswer::Refused(Refusal::Other),
        SaveOutcome::Canceled => UploadAnswer::Canceled,
        SaveOutcome::ServerAway => UploadAnswer::ServerAway,
        SaveOutcome::Refused(why) => match why {
            SaveRefusal::NoPermission => UploadAnswer::Refused(Refusal::NoPermission),
            SaveRefusal::NoRoom => UploadAnswer::Refused(Refusal::NoRoom),
            SaveRefusal::Gone => UploadAnswer::Refused(Refusal::Gone),
            SaveRefusal::ZipGone => UploadAnswer::Refused(Refusal::ZipGone),
            SaveRefusal::ZipCantChange => UploadAnswer::Refused(Refusal::ZipCantChange),
            SaveRefusal::NoLocalRoom => UploadAnswer::Refused(Refusal::NoLocalRoom),
            SaveRefusal::AccessWouldChange => UploadAnswer::Refused(Refusal::AccessWouldChange),
            SaveRefusal::SnapshotUnreadable => UploadAnswer::SourceGone,
            SaveRefusal::NotAFile | SaveRefusal::LinkOutOfReach => UploadAnswer::Refused(Refusal::Other),
            SaveRefusal::Other(error) => {
                log::warn!(target: LOG_TARGET, "a save back was refused; detail={:?}", error.log_detail());
                UploadAnswer::Refused(Refusal::Other)
            }
        },
    }
}
