//! One comparison with no session: walk both folders, classify, and hand the trees and pairs
//! back. The agent's `compare_folders` reads through it. A dialog keeps a session because a
//! person works the grid for minutes; a tool answers once and keeps nothing.
//!
//! It goes through the SAME walk (`walk::walk_trees`) and `classify` the dialog's job does,
//! so the tool and the dialog can't disagree about what a folder holds. What it adds is a
//! budget: a walk past it is detached and cancelled and answers [`OneShotEnd::TimedOut`],
//! never a partial comparison, since half a tree's counts would read as a wrong zero.

use std::time::Duration;

use cmdr_fs::deadline::{Raced, race_detached};
use cmdr_fs::rt::Runtime;
use cmdr_sync::classify::classify;
use cmdr_sync::model::{CompareOptions, SyncPairs, SyncTree};
use cmdr_sync::profiles::SyncLocation;
use tokio_util::sync::CancellationToken;

use super::error::SyncError;
use super::session::resolve_sides;
use super::walk::walk_trees;

/// A finished comparison: both trees and the classified pairs over them.
pub(crate) struct OneShot {
    pub left: SyncTree,
    pub right: SyncTree,
    pub pairs: SyncPairs,
}

/// Why a one-shot comparison has no answer.
#[derive(Debug)]
pub(crate) enum OneShotEnd {
    /// The walk ran past its budget and was cancelled.
    TimedOut,
    /// The comparison ended without trees: a side that can't be resolved or listed, a
    /// cancel, or a worker failure.
    Failed(SyncError),
}

impl From<SyncError> for OneShotEnd {
    fn from(error: SyncError) -> Self {
        Self::Failed(error)
    }
}

/// Compares `left` and `right` once. Cancelling `cancel` ends it with
/// `Failed(SyncError::Cancelled)`; `budget` ends it with [`OneShotEnd::TimedOut`].
///
/// The work runs in its own task and the budget races its JOIN HANDLE
/// (`cmdr_fs::deadline::race_detached`), ❌ never a timeout around the work itself:
/// past the budget the task is detached and its walk cancelled, so each read in
/// flight ends at its own next round trip instead of being dropped mid-read (which
/// wedges an MTP phone).
pub(crate) async fn compare_once(
    left: &SyncLocation,
    right: &SyncLocation,
    options: &CompareOptions,
    runtime: &Runtime,
    cancel: &CancellationToken,
    budget: Duration,
) -> Result<OneShot, OneShotEnd> {
    let walk_cancel = cancel.child_token();
    let work = {
        let (left, right, options, runtime, walk_cancel) = (
            left.clone(),
            right.clone(),
            options.clone(),
            runtime.clone(),
            walk_cancel.clone(),
        );
        async move {
            let (left_side, right_side) = resolve_sides(&left, &right).await?;
            let (left_tree, right_tree) =
                walk_trees(&left_side, &right_side, &options, &runtime, &walk_cancel, &|_| {}).await?;
            runtime
                .spawn_blocking(move || {
                    let pairs = classify(&left_tree, &right_tree, &options);
                    OneShot {
                        left: left_tree,
                        right: right_tree,
                        pairs,
                    }
                })
                .await
                .map_err(|e| SyncError::Internal { detail: e.to_string() })
        }
    };
    match race_detached(budget, work).await {
        Raced::Answered(Ok(done)) => {
            let done = done?;
            if cancel.is_cancelled() {
                return Err(SyncError::Cancelled.into());
            }
            Ok(done)
        }
        Raced::Answered(Err(join)) => Err(SyncError::Internal {
            detail: join.to_string(),
        }
        .into()),
        Raced::StillRunning(detached) => {
            // The work runs on to its own end; its walk is told to stop.
            walk_cancel.cancel();
            drop(detached);
            Err(OneShotEnd::TimedOut)
        }
    }
}
