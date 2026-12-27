//! The home-folder guard the frontend asks before a delete or move dialog or a folder's
//! rename editor opens. The rule is the engine's (`cmdr_operations`' `home_folder.rs`).

use cmdr_fs::volume::{VolumeId, root_volume_id, root_volume_id_ref};
use tokio::time::Duration;

use cmdr_fs::deadline::{BlockingBudget, blocking_with_timeout};
use cmdr_operations::{HomeFolderAction, WriteOperationError};

use crate::commands::wire_path;
use crate::operations_host::operations;

/// The refusal a delete, move, or rename of `sources` would meet for the person's
/// own home folder's sake, or `None` when it may go ahead (`cmdr-operations`'
/// `home_folder.rs`). Asked before a confirm dialog or the rename editor opens,
/// so no confirm UI ever shows for one the engine would refuse. A path compare
/// per source plus a `stat` per distinct parent folder, off the main thread: at
/// 200,000 sources the sync version held it 5 s (#1948). Before `install` there's
/// no engine, so nothing to refuse with yet; the start itself refuses then. A `..`
/// row refuses. A timeout or a spent budget answers `None`: the start refuses the
/// same way, so a lost answer only costs the early word.
#[tauri::command]
#[specta::specta]
pub async fn check_home_folder_guard(
    sources: Vec<String>,
    volume_id: Option<String>,
    action: HomeFolderAction,
) -> Option<WriteOperationError> {
    let engine = operations().ok()?;
    let hold = HOME_FOLDER_CHECKS.try_hold()?;
    blocking_with_timeout(HOME_FOLDER_CHECK_TIMEOUT, None, move || {
        // Held for as long as the thread runs, a stuck one included.
        let _hold = hold;
        let volume_id = volume_id.map_or_else(root_volume_id, VolumeId::from_wire);
        let sources =
            wire_path::pre_check_paths(&sources, volume_id == *root_volume_id_ref()).map_err(WriteOperationError::from);
        sources.map_or_else(Some, |sources| engine.home_folder_guard(&volume_id, &sources, action))
    })
    .await
}

/// A dead mount under a source's parent must never hold the dialog it guards.
const HOME_FOLDER_CHECK_TIMEOUT: Duration = Duration::from_secs(2);

/// F5, F6, F8, and drops re-ask faster than a dead mount answers: a spent budget
/// answers `None` rather than queue another stuck thread.
static HOME_FOLDER_CHECKS: BlockingBudget = BlockingBudget::new(4);
