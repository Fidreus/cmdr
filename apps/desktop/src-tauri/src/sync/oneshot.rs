//! One comparison with no session: walk both folders, classify, and hand the trees and pairs
//! back. The agent's `compare_folders` reads through it. A dialog keeps a session because a
//! person works the grid for minutes; a tool answers once and keeps nothing.
//!
//! It goes through the SAME walk (`walk::walk_trees`) and `classify` the dialog's job does,
//! so the tool and the dialog can't disagree about what a folder holds. What it adds is a
//! budget: a walk past it is cancelled and answers [`OneShotEnd::TimedOut`], never a partial
//! comparison, since half a tree's counts would read as a wrong zero.

use std::time::Duration;

use cmdr_fs::rt::Runtime;
use cmdr_sync::classify::classify;
use cmdr_sync::model::{CompareOptions, SyncPairs, SyncSide, SyncTree};
use cmdr_sync::profiles::SyncLocation;
use tokio_util::sync::CancellationToken;

use super::error::SyncError;
use super::session::resolve_side;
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
/// `Failed(SyncError::Cancelled)`; `budget` ends it with [`OneShotEnd::TimedOut`], and the
/// listings still in flight are told to stop (the walk's drop guard).
pub(crate) async fn compare_once(
    left: &SyncLocation,
    right: &SyncLocation,
    options: &CompareOptions,
    runtime: &Runtime,
    cancel: &CancellationToken,
    budget: Duration,
) -> Result<OneShot, OneShotEnd> {
    let walk_cancel = cancel.child_token();
    let work = async {
        let left_side = resolve_side(left, SyncSide::Left).await?;
        let right_side = resolve_side(right, SyncSide::Right).await?;
        let (left_tree, right_tree) =
            walk_trees(&left_side, &right_side, options, runtime, &walk_cancel, &|_| {}).await?;
        let options = options.clone();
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
    };
    match tokio::time::timeout(budget, work).await {
        Ok(done) => {
            let done = done?;
            if cancel.is_cancelled() {
                return Err(SyncError::Cancelled.into());
            }
            Ok(done)
        }
        Err(_elapsed) => {
            walk_cancel.cancel();
            Err(OneShotEnd::TimedOut)
        }
    }
}
