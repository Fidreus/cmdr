//! What "overwrite smaller" and "overwrite older" come to for one clash between volumes: the
//! comparison that turns each into an Overwrite or a Skip. Who asks, and what the answer does, is
//! `conflict.rs`'s.

use std::path::Path;
use std::sync::Arc;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::entry::FileEntry;
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::volume::{Volume, VolumeError};

use super::super::super::brought_before::looks_like_its_copy;
use super::super::super::state::WriteOperationState;
use super::super::super::types::ConflictResolution;
use super::super::volume_outage::through_outages;
use super::transfer_error::{PathRole, PathedVolumeError};

/// Volume-side counterpart of `reduce_conditional_resolution`. Maps the
/// conditional variants to `Overwrite` / `Skip` by comparing source vs dest
/// sizes (the source's from the caller's hint when it has one) or `modified_at`
/// timestamps. The destination is asked now, right before it would be replaced.
///
/// Strict comparison: equal sizes / equal mtimes / unknown values all reduce
/// to `Skip`. Volume backends may not always populate `modified_at` (SMB
/// servers vary, MTP usually does); in that case `OverwriteOlder` skips,
/// which is the safe default.
///
/// A stat that FAILS is ❌ never an unknown value (#1694): it rides out a
/// dropped share ([`through_outages`]), and an error the wait can't cure fails
/// the item on its side, so the person's conditional is reported as not done
/// rather than skipped with no word. Only `NotFound` is an answer (nothing to
/// compare, so it skips).
#[allow(
    clippy::too_many_arguments,
    reason = "both sides' volume and path, the source's size hint, plus the operation for the outage wait"
)]
pub(super) async fn reduce_volume_conditional_resolution(
    state: &Arc<WriteOperationState>,
    resolution: ConflictResolution,
    source_volume: &Arc<dyn Volume>,
    source_app: &AppPath,
    dest_volume: &Arc<dyn Volume>,
    dest_app: &AppPath,
    source_size_hint: Option<u64>,
) -> Result<ConflictResolution, PathedVolumeError> {
    let source = Side {
        volume: source_volume,
        path: source_app,
        role: PathRole::Source,
    };
    let dest = Side {
        volume: dest_volume,
        path: dest_app,
        role: PathRole::Destination,
    };
    Ok(match resolution {
        ConflictResolution::OverwriteSmaller => {
            let src_size = match source_size_hint {
                Some(s) => Some(s),
                None => source.stat(state).await?.and_then(|m| m.size),
            };
            // ❌ Never off a hint: that can be a listing from the start of the operation, and a
            // file saved since may be the bigger one by now.
            let dst_size = dest.stat(state).await?.and_then(|m| m.size);
            match (src_size, dst_size) {
                (Some(src), Some(dst)) if dst < src => ConflictResolution::Overwrite,
                (Some(src), Some(dst)) => {
                    log::info!(
                        target: "conflict_resolution",
                        // allowed-log-private: `src` and `dst` are byte sizes
                        "OverwriteSmaller (volume): skipping {} — destination not strictly smaller (src={src}, dst={dst})",
                        LogPrivate::path(dest_app)
                    );
                    ConflictResolution::Skip
                }
                _ => {
                    log::info!(
                        target: "conflict_resolution",
                        "OverwriteSmaller (volume): skipping {} — size unknown for source or destination (the volume backend may not surface it)",
                        LogPrivate::path(dest_app)
                    );
                    ConflictResolution::Skip
                }
            }
        }
        ConflictResolution::OverwriteOlder => {
            let src_t = source.stat(state).await?.and_then(|m| m.modified_at);
            let dst_t = dest.stat(state).await?.and_then(|m| m.modified_at);
            match (src_t, dst_t) {
                (Some(src), Some(dst)) if dst < src => ConflictResolution::Overwrite,
                (Some(_), Some(_)) => {
                    log::info!(
                        target: "conflict_resolution",
                        "OverwriteOlder (volume): skipping {} — destination not strictly older than source",
                        LogPrivate::path(dest_app)
                    );
                    ConflictResolution::Skip
                }
                _ => {
                    log::info!(
                        target: "conflict_resolution",
                        "OverwriteOlder (volume): skipping {} — modified time unknown for source or destination (some SMB servers don't surface it)",
                        LogPrivate::path(dest_app)
                    );
                    ConflictResolution::Skip
                }
            }
        }
        other => other,
    })
}

/// Where the stopped job this one takes the rest of put `source`, headed for `dest`.
pub(super) fn landed_before<'a>(
    state: &'a WriteOperationState,
    source: &AppPath,
    dest: &'a AppPath,
) -> Option<&'a AppPath> {
    state.placed.before.get()?.app_place_of(source, dest)
}

/// Whether the stopped job this one takes the rest of brought `source`, headed for the taken `dest`, over
/// already, and neither side changed since (`../../brought_before.rs`). A move finishes a file at its end
/// (`both_places.rs`), and a link, whose target is `link_target`, on its walk (`merge_leaves.rs::take_landed_link`).
pub(super) async fn was_brought_before(
    state: &Arc<WriteOperationState>,
    source: (&Arc<dyn Volume>, &AppPath),
    dest: (&Arc<dyn Volume>, &AppPath),
    link_target: Option<&Path>,
) -> Result<bool, PathedVolumeError> {
    let Some(landed) = landed_before(state, source.1, dest.1) else {
        return Ok(false);
    };
    if let Some(target) = link_target {
        let there = through_outages(state, &[dest.0], || async {
            let there = dest.0.read_link_target(landed).await;
            there.map_err(|e| PathedVolumeError::new(PathRole::Destination, landed, e))
        })
        .await;
        return match there {
            Ok(there) => Ok(there.as_deref() == Some(target)),
            Err(e) if state.work_stopped() || e.error.transport_fault().is_some() => Err(e),
            // No link there any more, or one it won't read: a clash like any other.
            Err(_) => Ok(false),
        };
    }
    let Some(size) = unchanged_since(state, source, (dest.0, landed)).await? else {
        return Ok(false);
    };
    state.both_places.note(source.1, landed, size);
    Ok(true)
}

/// The size of the file at `source` if `landed` still looks like the copy of it, or `None`.
pub(super) async fn unchanged_since(
    state: &Arc<WriteOperationState>,
    source: (&Arc<dyn Volume>, &AppPath),
    landed: (&Arc<dyn Volume>, &AppPath),
) -> Result<Option<u64>, PathedVolumeError> {
    let side = |(volume, path), role| Side { volume, path, role };
    let from = side(source, PathRole::Source).stat(state).await?;
    let to = side(landed, PathRole::Destination).stat(state).await?;
    let (Some(from), Some(to)) = (from, to) else {
        return Ok(None);
    };
    Ok(looks_like_its_copy(&from, &to).then(|| from.size.unwrap_or_default()))
}

/// Whether something holds the name `path` at the destination.
pub(super) async fn is_taken(
    state: &Arc<WriteOperationState>,
    volume: &Arc<dyn Volume>,
    path: &AppPath,
) -> Result<bool, PathedVolumeError> {
    let role = PathRole::Destination;
    Ok(Side { volume, path, role }.stat(state).await?.is_some())
}

/// One side of a conditional's comparison, stat'd for the facts it compares.
struct Side<'a> {
    volume: &'a Arc<dyn Volume>,
    path: &'a AppPath,
    role: PathRole,
}

impl Side<'_> {
    /// The destination's `fresh_metadata`, since it may be replaced on this answer, and the source's
    /// `get_metadata`, riding out a dropped share (a stat is safe to run
    /// twice). A side that isn't there is an answer, with no facts to compare
    /// (`None`, which skips); what the wait can't cure fails the item on this side.
    async fn stat(&self, state: &Arc<WriteOperationState>) -> Result<Option<FileEntry>, PathedVolumeError> {
        let asked = through_outages(state, &[self.volume], || async {
            let asked = match self.role {
                PathRole::Destination => self.volume.fresh_metadata(self.path).await,
                PathRole::Source => self.volume.get_metadata(self.path).await,
            };
            asked.map_err(|e| PathedVolumeError::new(self.role, self.path, e))
        })
        .await;
        match asked {
            Ok(entry) => Ok(Some(entry)),
            Err(e) if matches!(e.error, VolumeError::NotFound(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }
}
