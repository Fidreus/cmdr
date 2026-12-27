//! Removing an item the planner just verified, for an undo.

use std::sync::Arc;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::rt::Runtime as Handle;
use cmdr_fs::volume::Volume;
use cmdr_operation_log::rollback::ActRefusal;

use crate::unblocked_removal::{NodeKind, RemovalRefused};

/// The planner verified the item as this operation's own right before this
/// act, so what the removal clears is what the copy carried over
/// (`unblocked_removal.rs`).
pub(super) async fn delete_clearing_blockers(
    runtime: &Handle,
    volume: &Arc<dyn Volume>,
    path: &AppPath,
    kind: NodeKind,
) -> Result<(), ActRefusal> {
    crate::unblocked_removal::delete_clearing_blockers(runtime, volume, path, kind)
        .await
        .map_err(|refused| match refused {
            RemovalRefused::Volume(e) => ActRefusal::Volume(e),
            RemovalRefused::Locked => ActRefusal::Locked,
        })
}
