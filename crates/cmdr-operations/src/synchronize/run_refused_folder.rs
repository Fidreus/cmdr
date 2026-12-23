//! A batch whose destination FOLDER has a name the destination can't store.
//!
//! A new folder copies whole when it can, and the copy engine asks about its name like any
//! item's. When its rows land one by one (one entry the comparison left out is enough), the
//! folder is a batch's `dest_parent`, which the engine makes before it looks at a single item,
//! so its refusal ends that call with nobody asked. The run asks here, about the FOLDER, and a
//! Skip leaves out every batch under it. DETAILS § "A name the destination refuses".

use std::sync::Arc;

use cmdr_fs::app_path::{AppPath, AppPathBuf, PathArithmetic};
use cmdr_fs::volume::{Volume, VolumeError};
use cmdr_operation_log::types::SkipReason;

use super::super::super::refused_name::{RefusedItem, RefusedNameAnswer, ask_async, refusal_reason};
use super::super::super::state::WriteOperationState;
use super::super::super::transfer::volume::{PathRole, failed_path_text, map_volume_error};
use super::super::super::types::{RefusedNameReason, SourceItemOutcome, WriteOperationError, WriteOperationPhase};
use super::super::part_sink::PartSink;
use super::{CopyBatch, CopyItem, Ending, Runner};

/// The folder a destination refused the name of, at or above a batch's `dest_parent`.
pub(super) struct RefusedFolder {
    path: AppPathBuf,
    reason: RefusedNameReason,
    /// What a Stop ends the run with.
    error: WriteOperationError,
}

/// The folder `error` is about, when it's the destination refusing to make `dest_parent` for a
/// name on the way there. `None` for any other failure, an item's own refused name included:
/// the engine asked about that one already.
pub(super) async fn refused_folder(
    volume: &dyn Volume,
    dest_parent: &AppPath,
    error: &WriteOperationError,
) -> Option<RefusedFolder> {
    let (WriteOperationError::InvalidName { path, .. } | WriteOperationError::NameTooLong { path }) = error else {
        return None;
    };
    if *path != failed_path_text(dest_parent) {
        return None;
    }
    let mut refused = RefusedFolder {
        path: dest_parent.to_owned(),
        reason: refusal_reason(error)?,
        error: error.clone(),
    };
    // The refusal names the whole path, so the deepest folder that CAN be made says whose name
    // it was: the one below it. The engine was making these anyway.
    while let Some(parent) = refused.path.parent() {
        match volume.create_directory_all(parent).await {
            Err(e @ VolumeError::InvalidName(_)) => {
                let error = map_volume_error(&failed_path_text(parent), PathRole::Destination, e);
                refused = RefusedFolder {
                    path: parent.to_owned(),
                    reason: refusal_reason(&error)?,
                    error,
                };
            }
            Ok(_) => break,
            // Can't tell which one: the failure stands.
            Err(_) => return None,
        }
    }
    Some(refused)
}

impl Runner {
    /// Skips `batch` when the person already left out a folder it lands in or under, and says
    /// whether it did.
    pub(super) fn left_out_with_its_folder(&mut self, batch: &CopyBatch) -> bool {
        let left_out = self
            .left_out_folders
            .iter()
            .any(|(to, folder)| *to == batch.from.other() && batch.dest_parent.starts_with(folder));
        if left_out {
            for item in &batch.items {
                self.settle_unrun(
                    &item.source,
                    SourceItemOutcome::Skipped,
                    false,
                    Some(SkipReason::NameRefused),
                    item.size,
                    WriteOperationPhase::Copying,
                );
            }
        }
        left_out
    }

    /// Asks about `folder`, whose refusal ended `batch` before any of `kept` was reached. A Skip
    /// leaves them out, and every later batch under the folder.
    pub(super) async fn ask_about_refused_folder(
        &mut self,
        part: &Arc<WriteOperationState>,
        sink: &PartSink,
        batch: &CopyBatch,
        kept: &[&CopyItem],
        folder: RefusedFolder,
    ) -> Option<Ending> {
        let item = RefusedItem {
            operation_id: &self.id,
            source_path: source_folder(batch, kept, &folder.path),
            dest_path: failed_path_text(&folder.path),
            source_size: None,
            source_is_directory: true,
            reason: folder.reason,
        };
        match ask_async(part, sink, &item).await {
            RefusedNameAnswer::Skip => {
                // The rate never counts a skip as work done (`note_skipped`).
                self.state.note_skipped(kept.len(), kept.iter().map(|i| i.size).sum());
                for item in kept {
                    self.report(
                        &item.source,
                        SourceItemOutcome::Skipped,
                        false,
                        Some(SkipReason::NameRefused),
                    );
                }
                self.left_out_folders.push((batch.from.other(), folder.path));
                self.tick(WriteOperationPhase::Copying);
                None
            }
            RefusedNameAnswer::Stop => Some(Ending::Failed(folder.error)),
            RefusedNameAnswer::Cancelled => Some(Ending::Cancelled),
        }
    }
}

/// The source folder that lands as `folder`: as far above an item as `folder` is above its
/// landing (a landing names the same place as its source, `start.rs::landing_of`).
fn source_folder(batch: &CopyBatch, kept: &[&CopyItem], folder: &AppPath) -> String {
    let above = batch.dest_parent.names().count() - folder.names().count();
    let source = kept.first().and_then(|item| {
        let mut at = item.source.parent()?;
        for _ in 0..above {
            at = at.parent()?;
        }
        Some(at)
    });
    failed_path_text(source.unwrap_or(folder))
}
