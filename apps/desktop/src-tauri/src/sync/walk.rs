//! The app's read of two folders into trees: the one walk a dialog session's job (`session.rs`) and
//! a tool's one-shot comparison (`oneshot.rs`) share, so both see a folder the same way. The walk
//! itself is `cmdr_sync::walk::walk_pair`; this maps its end into the host's typed [`SyncError`].

use std::sync::Arc;

use cmdr_fs::rt::Runtime;
use cmdr_sync::model::{CompareOptions, SyncTree};
use cmdr_sync::walk::{WalkProgress, walk_pair};
use tokio_util::sync::CancellationToken;

use super::error::SyncError;
use super::facts::Side;

/// Walks both sides into one tree each. Cancelling `cancel` ends it with [`SyncError::Cancelled`].
pub(crate) async fn walk_trees(
    left: &Side,
    right: &Side,
    options: &CompareOptions,
    runtime: &Runtime,
    cancel: &CancellationToken,
    on_progress: &(dyn Fn(WalkProgress) + Sync),
) -> Result<(SyncTree, SyncTree), SyncError> {
    walk_pair(
        (Arc::clone(&left.volume), left.root.clone()),
        (Arc::clone(&right.volume), right.root.clone()),
        options,
        runtime,
        cancel,
        on_progress,
    )
    .await
    .map_err(SyncError::of_walk)
}
