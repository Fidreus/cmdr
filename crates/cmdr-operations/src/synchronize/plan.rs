//! What a run was admitted to do: its deletes and copies, resolved under their roots. `start.rs`
//! makes it, and `run.rs` works it off.

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::volume::Volume;

use super::super::source_binding::SourceFingerprint;
use super::super::target_binding::TargetExpectation;
use super::SyncSide;
use super::parts::PartKind;

/// A run's steps, resolved under their roots and put in run order.
pub(super) struct Plan {
    pub(super) deletes: Vec<DeleteItem>,
    pub(super) batches: Vec<CopyBatch>,
}

impl Plan {
    pub(super) fn items(&self) -> usize {
        self.deletes.len() + self.batches.iter().map(|b| b.items.len()).sum::<usize>()
    }

    pub(super) fn bytes(&self) -> u64 {
        self.deletes.iter().map(|d| d.size).sum::<u64>()
            + self.batches.iter().flat_map(|b| &b.items).map(|i| i.size).sum::<u64>()
    }
}

/// One item a run takes away.
pub(super) struct DeleteItem {
    pub(super) side: SyncSide,
    pub(super) path: AppPathBuf,
    pub(super) via: DeleteVia,
    pub(super) target: TargetExpectation,
    pub(super) size: u64,
    /// The replaced entry this delete makes room for, if it's part of a type
    /// replacement.
    pub(super) replacement: Option<AppPathBuf>,
    /// How many names below its root: folders go deepest first.
    pub(super) depth: usize,
    /// Its folder lists two files under its name (`twin_names.rs`), so its path may open the one
    /// the comparison paired: it stays.
    pub(super) shares_its_name: bool,
}

impl DeleteItem {
    /// A folder: removed only once it's empty, never recursively.
    pub(super) fn is_folder(&self) -> bool {
        self.target == TargetExpectation::Directory
    }

    pub(super) fn part_kind(&self) -> PartKind {
        match self.via {
            DeleteVia::Trash => PartKind::Trash(self.side),
            DeleteVia::Permanent => PartKind::Delete(self.side),
            DeleteVia::Aside { .. } => PartKind::Aside(self.side),
        }
    }
}

/// How a delete takes its item away.
pub(super) enum DeleteVia {
    Trash,
    Permanent,
    /// Into this folder, on the same volume.
    Aside {
        into: AppPathBuf,
    },
}

/// Copies from one side into one destination folder, under one policy.
pub(super) struct CopyBatch {
    pub(super) from: SyncSide,
    pub(super) overwrite: bool,
    pub(super) dest_parent: AppPathBuf,
    pub(super) items: Vec<CopyItem>,
}

/// One item a run copies.
pub(super) struct CopyItem {
    pub(super) source: AppPathBuf,
    pub(super) landing: AppPathBuf,
    pub(super) fingerprint: SourceFingerprint,
    pub(super) target: TargetExpectation,
    pub(super) size: u64,
    /// The replaced entry's place this copy lands in, if it's part of a type
    /// replacement: it runs only once that place is empty.
    pub(super) replacement: Option<AppPathBuf>,
    /// Its folder lists two files under its name (`twin_names.rs`): the one its path opens is
    /// copied, and the completion names the other.
    pub(super) shares_its_name: bool,
}

impl CopyItem {
    /// Whether its source is still what the plan saw (its fingerprint, in the
    /// namespace the fingerprint names).
    pub(super) async fn source_holds(&self, volume: &dyn Volume) -> bool {
        self.fingerprint.still_holds_on(volume, &self.source).await
    }
}
