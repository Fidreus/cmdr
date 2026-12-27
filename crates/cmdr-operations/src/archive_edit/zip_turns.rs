//! Whose turn it is to rewrite a zip ([`ZipTurns`]). Two edits of one zip mustn't overlap: each lands only
//! over the zip it read, so the second to land would be refused or start over, its rewrite for nothing.
//!
//! **Beside the lane** (`routing.rs::zip_lane`), which goes by the path an edit was given. One zip can
//! be reached under several, through a link to it or to a folder above it, and only the drive knows.
//! Asking takes a round trip, so it's no question for a start, which picks the lanes. The lane keeps
//! the usual case in the queue, and the footprint keeps "Start now" from skipping it
//! (`manager/footprint.rs`); the turn, taken as the edit runs, covers the rest.
//!
//! **On the local disk alone.** On a server, each edit builds in a temp of its own that no other edit
//! clears, and lands only over the zip it read, so two at once end in one that starts over or says
//! the zip changed. That's not worth a question to the server for every edit.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use cmdr_fs::app_path::AppPath;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::volume::{Volume, VolumeId};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

use super::edit_error::EditError;
use crate::state::WriteOperationState;

/// Every zip an edit works on or waits for, by where it really is.
// DEFAULT-OK: nobody works on any zip yet.
#[derive(Default)]
pub(crate) struct ZipTurns(Mutex<HashMap<String, Weak<AsyncMutex<()>>>>);

/// Its zip is this edit's alone until it's dropped.
#[must_use]
pub(crate) struct ZipTurn(#[allow(dead_code, reason = "held for its drop")] OwnedMutexGuard<()>);

/// Waits for the zip at `archive` on `parent_volume_id`, for the edit of `state`, whose stop ends the
/// wait. `None` when nothing serves the id.
pub(super) async fn take(
    state: &WriteOperationState,
    parent_volume_id: &VolumeId,
    archive: &AppPath,
) -> Result<Option<ZipTurn>, EditError> {
    let Some(parent) = state.volume(parent_volume_id) else {
        return Ok(None);
    };
    let turns = state.scope().stores().zip_turns();
    tokio::select! {
        biased;
        turn = turns.take(&*parent, parent_volume_id, archive) => Ok(Some(turn)),
        () = state.stop_work.cancelled() => Err(EditError::Cancelled),
    }
}

impl ZipTurns {
    /// Waits for the zip at `archive` on `parent`, `parent_volume_id`.
    pub(crate) async fn take(&self, parent: &dyn Volume, parent_volume_id: &VolumeId, archive: &AppPath) -> ZipTurn {
        let key = match parent.supports_local_fs_access() {
            // One zip can be reached under two ids too: the disk's, and its own drive's. Where nobody
            // can say where it is, the path stands in, as for the lane.
            true => {
                let real = parent.resolved_path(archive).await.known();
                real.as_deref().unwrap_or(archive).wire().into_owned()
            }
            false => format!("{}:{}", parent_volume_id.as_str(), archive.wire()),
        };
        let turn = {
            let mut zips = self.0.lock_ignore_poison();
            zips.retain(|_, turn| turn.strong_count() > 0);
            let known = zips.get(&key).and_then(Weak::upgrade);
            known.unwrap_or_else(|| {
                let turn = Arc::default();
                zips.insert(key, Arc::downgrade(&turn));
                turn
            })
        };
        ZipTurn(turn.lock_owned().await)
    }
}
