//! Why a Synchronize folders command didn't answer. Typed, so the dialog words it.

use cmdr_fs::volume::VolumeError;
use cmdr_operations::WriteOperationError;
use cmdr_sync::guards::GuardRefusal;
use cmdr_sync::model::SyncSide;
use cmdr_sync::plan::ActionRefusal;
use cmdr_sync::walk::WalkError;
use serde::{Deserialize, Serialize};

use super::wire::SyncReview;

/// Why a sync session command didn't answer.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SyncError {
    /// No session has that id: the dialog closed it, the main window closed, or
    /// newer sessions pushed it out.
    SessionNotFound,
    /// The first comparison hasn't finished, or ended without trees (cancelled or
    /// refused): wait for it, or open again.
    NotReady,
    /// A walk or content pass is running; cancel it or wait for it first.
    Busy,
    /// The person cancelled the walk or the content pass. A content pass keeps the
    /// pairs it settled; a cancelled re-walk keeps the comparison that was there.
    Cancelled,
    /// No volume answers for that side's id (unplugged, disconnected).
    VolumeNotFound {
        /// Which side.
        side: SyncSide,
    },
    /// That side's folder can't be listed: missing, a file, refused, or silent.
    RootUnreadable {
        /// Which side.
        side: SyncSide,
        /// What the volume answered.
        error: VolumeError,
    },
    /// That side's path isn't a folder path Cmdr can read.
    InvalidPath {
        /// Which side.
        side: SyncSide,
    },
    /// That side holds more entries than one comparison can (over four billion).
    TooLarge {
        /// Which side.
        side: SyncSide,
    },
    /// The row id names no row of this comparison.
    UnknownItem,
    /// The row ids came from an earlier comparison (a re-compare, a re-classify,
    /// or a mode change rebuilt the rows since): fetch the rows again.
    StaleRows,
    /// Both roots are one folder, whatever their paths say: a link can lead from
    /// one to the other.
    SameFolder,
    /// One root holds the other, on the same storage: they aren't two trees to
    /// compare.
    RootsOverlap,
    /// Something a run depends on changed since the review the person saw (a
    /// side's trash, writability, or route, a setting, or the plan): here's the
    /// new review, to show before starting.
    ReviewChanged {
        /// The review as it stands now.
        review: Box<SyncReview>,
    },
    /// The plan's rules refuse that action for the row.
    ActionRefused {
        /// Why.
        refusal: ActionRefusal,
    },
    /// The row is inside `.cmdr-sync`, the folder a run keeps set-aside files in,
    /// which a sync never acts on.
    SetAsideFolder,
    /// The plan can't run: the guards refuse it. The person changes the plan or
    /// the options.
    GuardRefused {
        /// Every refusal, in the guards' order.
        refusals: Vec<GuardRefusal>,
    },
    /// Nothing in the plan copies or deletes anything.
    NothingToDo,
    /// The write engine refused the run before anything was queued.
    CouldntStart {
        /// The engine's typed refusal.
        error: WriteOperationError,
    },
    /// The worker failed; `detail` is log text only.
    Internal {
        /// For the log.
        detail: String,
    },
}

impl SyncError {
    /// The typed answer for a walk that ended without trees.
    pub(crate) fn of_walk(error: WalkError) -> Self {
        match error {
            WalkError::RootUnreadable { side, error } => Self::RootUnreadable { side, error },
            WalkError::TooLarge(side) => Self::TooLarge { side },
            WalkError::Cancelled => Self::Cancelled,
        }
    }
}

impl std::fmt::Display for SyncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Log text only; the dialog words every variant from the catalog.
        match self {
            Self::SessionNotFound => write!(f, "no sync session has that id"),
            Self::NotReady => write!(f, "the comparison isn't ready"),
            Self::Busy => write!(f, "a walk or content pass is running"),
            Self::Cancelled => write!(f, "cancelled"),
            Self::VolumeNotFound { side } => write!(f, "no volume for the {side:?} side"),
            Self::RootUnreadable { side, .. } => write!(f, "the {side:?} folder can't be listed"),
            Self::InvalidPath { side } => write!(f, "the {side:?} path isn't a folder path"),
            Self::TooLarge { side } => write!(f, "the {side:?} side is too large"),
            Self::UnknownItem => write!(f, "no such row"),
            Self::StaleRows => write!(f, "the row ids are from an earlier comparison"),
            Self::SameFolder => write!(f, "both sides are the same folder"),
            Self::RootsOverlap => write!(f, "one root holds the other"),
            Self::ReviewChanged { .. } => write!(f, "the review changed since it was shown"),
            Self::ActionRefused { refusal } => write!(f, "action refused: {refusal:?}"),
            Self::SetAsideFolder => write!(f, "the set-aside folder isn't synced"),
            Self::GuardRefused { refusals } => write!(f, "the guards refuse the plan: {refusals:?}"),
            Self::NothingToDo => write!(f, "the plan copies and deletes nothing"),
            Self::CouldntStart { .. } => write!(f, "the write engine refused the run"),
            Self::Internal { detail } => write!(f, "internal: {detail}"),
        }
    }
}

impl std::error::Error for SyncError {}
