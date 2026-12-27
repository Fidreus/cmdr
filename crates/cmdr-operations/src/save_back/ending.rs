//! What a save that stopped came to: the typed answer the person's app gets, off the engine's error.

use std::sync::atomic::Ordering;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::volume::VolumeError;

use super::{Placing, SaveOutcome, SaveRefusal};
use crate::archive_edit::{EditLeftovers, PlaceError};
use crate::transfer::original_look::OriginalLook;
use crate::types::WriteOperationError;

impl Placing<'_> {
    /// What a save that stopped came to. Takes what the landing left on the operation, and hands
    /// temps the server wouldn't delete to the background cleanup.
    pub(super) async fn ended(&self, stopped: PlaceError, at: &AppPath) -> SaveOutcome {
        let in_doubt = self.state.landing_in_doubt.load(Ordering::Relaxed);
        let landing_left_open = in_doubt || self.left_a_landing_open();
        let leftovers = EditLeftovers::of(self.state, self.volume_id, None);
        let error = match stopped {
            // Cancelled while the server was away in the middle of the landing: it may have landed
            // with its answer lost, or the volume's next sweep finishes it or takes it back. So
            // nothing says the file is as it was.
            PlaceError::Cancelled if landing_left_open => return SaveOutcome::ServerAway,
            PlaceError::Cancelled => return SaveOutcome::Canceled,
            // ❗ Whatever the landing left aside: the sweep that follows the volume's return
            // settles it, and the save goes on from there by itself.
            PlaceError::Op(error) if is_away(&error) || (in_doubt && names_no_reason(&error)) => {
                return SaveOutcome::ServerAway;
            }
            PlaceError::Op(error) => leftovers.beside(error),
        };
        match error {
            // The staged landing's word for "not the file the look describes" (`only_over`).
            WriteOperationError::ArchiveChangedMeanwhile { .. } => match self.volume.fresh_metadata(at).await {
                Ok(now) => SaveOutcome::OriginalChanged {
                    now: Some(OriginalLook::of(&now)),
                },
                Err(VolumeError::NotFound(_)) => SaveOutcome::Refused(SaveRefusal::Gone),
                Err(_) => SaveOutcome::OriginalChanged { now: None },
            },
            WriteOperationError::PermissionDenied { .. } | WriteOperationError::ReadOnlyDevice { .. } => {
                SaveOutcome::Refused(SaveRefusal::NoPermission)
            }
            WriteOperationError::DestinationFull { .. } | WriteOperationError::InsufficientSpace { .. } => {
                SaveOutcome::Refused(SaveRefusal::NoRoom)
            }
            WriteOperationError::DestinationNotFound { .. } | WriteOperationError::SourceNotFound { .. } => {
                SaveOutcome::Refused(SaveRefusal::Gone)
            }
            WriteOperationError::ArchiveAccessWouldChange { .. } => {
                SaveOutcome::Refused(SaveRefusal::AccessWouldChange)
            }
            other => SaveOutcome::Refused(self.why_not(other, at).await),
        }
    }

    /// The reason behind a refusal that names none. An SFTP server has one answer for every write
    /// it can't do, a full disk included, so the room is asked for.
    async fn why_not(&self, error: WriteOperationError, at: &AppPath) -> SaveRefusal {
        // One of these says where the bytes are, which outranks why they're there.
        if !names_no_reason(&error) {
            return SaveRefusal::Other(Box::new(error));
        }
        let Some(size) = self.snapshot_size() else {
            return SaveRefusal::SnapshotUnreadable;
        };
        let budget = self.state.cleanup_policy.inline_budget;
        let asked = crate::rt::time::timeout(budget, self.volume.get_space_info_at(at)).await;
        match asked {
            Ok(Ok(space)) if space.available_bytes().is_some_and(|free| free < size) => SaveRefusal::NoRoom,
            _ => SaveRefusal::Other(Box::new(error)),
        }
    }
}

/// Whether all it says is that a step went wrong.
fn names_no_reason(error: &WriteOperationError) -> bool {
    matches!(
        error,
        WriteOperationError::IoError { .. } | WriteOperationError::WriteError { .. }
    )
}

/// Whether a step stopped because nothing answers there, rather than for an answer it got.
fn is_away(error: &WriteOperationError) -> bool {
    matches!(
        error,
        WriteOperationError::ServerConnectionLost { .. }
            | WriteOperationError::DirectConnectionOff { .. }
            | WriteOperationError::ConnectionInterrupted { .. }
            | WriteOperationError::DeviceDisconnected { .. }
            | WriteOperationError::SourceNotConnected { .. }
            | WriteOperationError::DestinationNotConnected { .. }
    )
}
