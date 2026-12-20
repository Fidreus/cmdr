//! Which transfer a copy-or-move tool runs, apart from `transfer.rs` so the answer's wording
//! (`transfer_answer.rs`) and the tools can name it without a cycle.

use cmdr_operations::PlannedWrite;

/// Which transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferKind {
    /// Land copies of the sources in the destination.
    Copy,
    /// Land the sources themselves in the destination.
    Move,
}

impl TransferKind {
    pub(super) fn planned(self) -> PlannedWrite {
        match self {
            Self::Copy => PlannedWrite::Copy,
            Self::Move => PlannedWrite::Move,
        }
    }

    pub(super) fn token(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Move => "move",
        }
    }
}
