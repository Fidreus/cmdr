//! Deleting files on a volume one by one, for a caller that looked at each itself (a synchronize
//! run): the lock question first, then the delete, its outages waited out and its row journaled.

use std::sync::Arc;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::volume::{Volume, VolumeId};

use super::super::state::WriteOperationState;
use super::super::types::WriteOperationError;
use super::run::DeleteRun;
use super::run::outage::{Listed, Removed, Start};

/// Deletes the file or link at `at`, which the caller just read as `entry` and matched, waiting
/// out an outage, and journals it as deleted from `named`: a synchronize run deletes a replaced
/// entry where it set it aside, and the person knows it by its own name.
///
/// # Errors
///
/// What stopped it, named as `named`.
pub(crate) async fn delete_checked_file(
    volume: &Arc<dyn Volume>,
    volume_id: &VolumeId,
    state: &Arc<WriteOperationState>,
    at: &AppPath,
    named: &AppPath,
    entry: &cmdr_fs::entry::FileEntry,
) -> Result<(), WriteOperationError> {
    let listed = Listed::of(entry);
    // What's on the way to `at` is its caller's to know, so it's a run of this one item.
    let run = DeleteRun::before_the_walk(volume, state, std::slice::from_ref(&at.to_owned()), None);
    match run.delete_entry(at, listed, Start::Now).await {
        Ok(Removed::Deleted) => super::super::journal::record_volume_leaf(
            state.scope(),
            cmdr_operation_log::types::EntryType::File,
            volume_id,
            named,
            None,
            entry.size.and_then(|size| i64::try_from(size).ok()),
            None,
            false,
            cmdr_operation_log::types::ItemOutcome::Done,
        ),
        // Someone else took it: what the step wanted holds, and this run removed nothing.
        Ok(Removed::AlreadyGone) => {}
        Err(stop) => return Err(stop.into_error(named, volume.as_ref())),
    }
    Ok(())
}
