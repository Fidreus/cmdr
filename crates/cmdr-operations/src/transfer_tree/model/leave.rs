//! The files a transfer leaves as they were: the ones it skipped, and the ones an earlier run of the job had
//! brought already.

use super::{FolderAgg, LeafState, NodeId, TreeModel};

/// What a file the transfer left as it was reads as. `NotLanded::left_as` answers it, ❌ never a function here:
/// `endings` comes after this module, through the scan cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LeftAs {
    Skipped,
    AlreadyThere,
}

impl LeftAs {
    pub(super) fn state(self) -> LeafState {
        match self {
            Self::Skipped => LeafState::Skipped,
            Self::AlreadyThere => LeafState::AlreadyThere,
        }
    }

    pub(super) fn count(self, agg: &mut FolderAgg) -> &mut u32 {
        match self {
            Self::Skipped => &mut agg.skipped,
            Self::AlreadyThere => &mut agg.already_there,
        }
    }
}

impl TreeModel {
    /// [`Self::leave`] for one the transfer skipped.
    #[cfg(test)]
    pub(crate) fn skip(&mut self, file: NodeId) {
        self.leave(file, LeftAs::Skipped);
    }

    /// A file the transfer left as it was: done for the bars, counted under what it's left `as_`.
    pub(crate) fn leave(&mut self, file: NodeId, as_: LeftAs) {
        if !self.settle(file, as_.state()) {
            return;
        }
        let size = self.file_size(file).unwrap_or(0);
        self.for_each_ancestor(file, |agg| {
            agg.files_done += 1;
            agg.bytes_done = agg.bytes_done.saturating_add(size);
            *as_.count(agg) += 1;
        });
    }

    /// `top` was skipped whole (a top-level Skip, a bulk pre-known conflict):
    /// every file below it not already settled is skipped.
    #[cfg(test)]
    pub(crate) fn skip_subtree(&mut self, top: NodeId) {
        self.leave_subtree(top, LeftAs::Skipped);
    }

    /// `top` was left whole, like [`Self::leave`].
    pub(crate) fn leave_subtree(&mut self, top: NodeId, as_: LeftAs) {
        self.settle_subtree(top, Some(as_));
    }
}
