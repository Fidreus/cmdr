//! The run's half of "a sync never deletes recursively": a folder delete that
//! removes the folder only once it's empty, and a type replacement as one unit
//! (its removal waits on its copies' sources, its copies on its place being
//! empty), and one item to the OS trash. `crates/cmdr-operations/DETAILS.md` § "Synchronize".

use std::collections::HashSet;
use std::sync::Arc;

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::volume::{Volume, VolumeError};
use cmdr_operation_log::types::SkipReason;

use super::super::super::state::WriteOperationState;
use super::super::super::target_binding::TargetExpectation;
use super::super::super::types::{SourceItemOutcome, WriteOperationError, WriteOperationPhase};
use super::super::part_sink::PartSink;
use super::{DeleteItem, Plan, Runner};

impl Runner {
    /// The replacements none of whose copies still has its reviewed source (a
    /// replacement with no copy at all among them). `None` when cancelled.
    pub(super) async fn replacements_held_back(&self, plan: &Plan) -> Option<HashSet<AppPathBuf>> {
        let units: HashSet<&AppPathBuf> = plan.deletes.iter().filter_map(|d| d.replacement.as_ref()).collect();
        let mut held = HashSet::new();
        for unit in units {
            let mut any_holds = false;
            for batch in &plan.batches {
                let source_volume = self.volume(batch.from);
                for item in batch.items.iter().filter(|i| i.replacement.as_ref() == Some(unit)) {
                    if self.state.stop_or_park_async().await {
                        return None;
                    }
                    if item.source_holds(&**source_volume).await {
                        any_holds = true;
                        break;
                    }
                }
                if any_holds {
                    break;
                }
            }
            if !any_holds {
                held.insert(unit.clone());
            }
        }
        Some(held)
    }

    /// The replaced places that are empty now: their copies may land.
    pub(super) async fn replacements_cleared(&self, plan: &Plan) -> HashSet<AppPathBuf> {
        let mut cleared = HashSet::new();
        for batch in &plan.batches {
            let dest_volume = self.volume(batch.from.other());
            for unit in batch.items.iter().filter_map(|i| i.replacement.as_ref()) {
                if cleared.contains(unit) {
                    continue;
                }
                if matches!(
                    TargetExpectation::read(&**dest_volume, unit).await,
                    Ok(TargetExpectation::Absent)
                ) {
                    cleared.insert(unit.clone());
                }
            }
        }
        cleared
    }

    /// A folder delete: the folder goes only if it's empty now, by the volume's
    /// non-recursive delete (`Volume::delete_directory`, which every backend
    /// refuses for a folder holding anything). A folder still holding something
    /// is kept and reported so (`DirNotEmpty`), never a failure: what's in it is
    /// either new since the review, never named by the plan, or a child the run
    /// left. The empty folder holds nothing to trash or set aside, so the route
    /// doesn't apply, and nothing is journaled.
    pub(super) async fn remove_empty_folder(
        &mut self,
        volume: &Arc<dyn Volume>,
        item: &DeleteItem,
        phase: WriteOperationPhase,
    ) {
        match volume.delete_directory(&item.path, None).await {
            Ok(()) | Err(VolumeError::NotFound(_)) => {
                self.settle_unrun(&item.path, SourceItemOutcome::Done, true, None, item.size, phase);
            }
            // A backend that can't remove a folder by itself leaves it, kept.
            Err(VolumeError::NotSupported) => {
                self.settle_unrun(
                    &item.path,
                    SourceItemOutcome::Skipped,
                    false,
                    Some(SkipReason::UnverifiablePrecondition),
                    item.size,
                    phase,
                );
            }
            Err(error) => {
                // Kept when it holds something: the backend's own class, or a
                // listing that still finds an entry. ❌ Never the message's words.
                let holds = matches!(error, VolumeError::HoldsUnlistedItems(_))
                    || error.os_class() == Some(cmdr_fs::os_error::OsErrorClass::NotEmpty)
                    || volume
                        .list_directory(&item.path, None)
                        .await
                        .is_ok_and(|entries| !entries.is_empty());
                if holds {
                    self.settle_unrun(
                        &item.path,
                        SourceItemOutcome::Skipped,
                        false,
                        Some(SkipReason::DirNotEmpty),
                        item.size,
                        phase,
                    );
                } else {
                    log::warn!(
                        target: "sync",
                        "sync {}: an empty folder wouldn't go: {}",
                        self.id,
                        cmdr_fs::log_error::LogError(&error)
                    );
                    self.settle_unrun(&item.path, SourceItemOutcome::Failed, false, None, item.size, phase);
                }
            }
        }
    }
}

/// One item to the OS trash, on the blocking pool (`trashItemAtURL` blocks).
#[cfg(not(target_family = "wasm"))]
pub(super) async fn trash_one(
    part: &Arc<WriteOperationState>,
    sink: Arc<PartSink>,
    operation_id: &str,
    path: std::path::PathBuf,
) -> Result<(), WriteOperationError> {
    let runtime = part.scope().host().runtime();
    let state = Arc::clone(part);
    let operation_id = operation_id.to_string();
    let shown = crate::wire_paths::engine_text(&path);
    runtime
        .spawn_blocking(move || {
            crate::delete::trash::trash_files_with_progress(
                &*sink,
                &operation_id,
                &state,
                &[path],
                None,
                crate::delete::trash::FinderFallback::Off,
            )
        })
        .await
        .unwrap_or_else(|_| {
            Err(WriteOperationError::IoError {
                path: shown,
                message: "the trash stopped before it answered".into(),
            })
        })
}

/// The browser build has no OS trash; the start refused any trash step.
#[cfg(target_family = "wasm")]
pub(super) async fn trash_one(
    _part: &Arc<WriteOperationState>,
    _sink: Arc<PartSink>,
    _operation_id: &str,
    path: std::path::PathBuf,
) -> Result<(), WriteOperationError> {
    Err(WriteOperationError::TrashNotSupported {
        path: crate::wire_paths::engine_text(&path),
    })
}
