//! The checks a plan passes before the confirmation lets it run. Pure and
//! wasm-clean: the host reads each side's facts off its volume ([`SideFacts`]) and
//! hands them in with the plan.
//!
//! A [`GuardRefusal`] stops the run; the user changes the plan or the options. A
//! [`SyncWarning`] lets it run, and the confirmation shows it as its own group
//! ("Older overwrites newer" first, permanent deletes with their explanation).
//! Both are typed so the frontend words them; nothing here produces prose.
//!
//! These are the PLAN's checks. The run re-checks every item just before it acts
//! (`ExpectedTargets` in `cmdr-operations`), so a file that changed between the
//! comparison and the run is skipped, not overwritten.
//!
//! The entry point (S1):
//!
//! ```text
//! pub fn check(
//!     pairs: &SyncPairs,
//!     left: &SyncTree,
//!     right: &SyncTree,
//!     mode: SyncMode,
//!     left_facts: SideFacts,
//!     right_facts: SideFacts,
//!     limits: GuardLimits,
//! ) -> GuardOutcome
//! ```
//!
//! What each refusal and warning counts, and over what: `DETAILS.md` § "Guards".

use serde::{Deserialize, Serialize};

use crate::model::SyncSide;

/// The share of a target's entries a run may delete before it's refused, in
/// percent: [`GuardLimits::max_removal_percent`]'s default.
pub const DEFAULT_MAX_REMOVAL_PERCENT: u8 = 50;

/// The limits a plan is held to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuardLimits {
    /// The most a run may delete on one side, as a percentage of that side's
    /// entries. 100 turns the check off.
    pub max_removal_percent: u8,
}

impl Default for GuardLimits {
    fn default() -> Self {
        Self {
            max_removal_percent: DEFAULT_MAX_REMOVAL_PERCENT,
        }
    }
}

/// A route that serves a root instead of the drive under it. A sync refuses to
/// write into any of them; the host maps `cmdr_fs`'s `RoutedKind` here (an
/// archive inside a snapshot is an `Archive`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum SyncRoute {
    /// Inside a `.zip` or other archive.
    Archive,
    /// Inside a repo's virtual `.git` trees.
    Git,
    /// Inside a restic repo's snapshots.
    Restic,
}

/// What the host knows about one side's volume and root, read before the guards
/// run. Not a wire type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SideFacts {
    /// The volume takes no writes.
    pub read_only: bool,
    /// Deletes there go to a trash; otherwise they're permanent.
    pub has_trash: bool,
    /// The volume reports upload times, not modification times (S3), so dates
    /// say nothing about which copy is newer.
    pub dates_are_upload_times: bool,
    /// The route serving the root, if one does.
    pub route: Option<SyncRoute>,
}

/// Why a plan can't run. Typed, so the frontend words it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum GuardRefusal {
    /// The run would delete more of one side than the limit allows.
    TooManyRemovals {
        /// The side losing entries.
        side: SyncSide,
        /// How many entries the run deletes there.
        removing: u64,
        /// How many entries that side holds.
        total: u64,
        /// The limit it passed, in percent.
        limit_percent: u8,
    },
    /// A mirror from an empty root would delete everything on the other side,
    /// the classic unplugged-drive accident.
    EmptySideWouldMirror {
        /// The empty side.
        side: SyncSide,
    },
    /// The run writes to a side that takes no writes.
    ReadOnlyTarget {
        /// The side it would write to.
        side: SyncSide,
    },
    /// The run writes into an archive or a snapshot.
    RootInsideRoute {
        /// The side it would write to.
        side: SyncSide,
        /// What serves that root.
        route: SyncRoute,
    },
}

/// Something the confirmation shows before a run, which doesn't stop it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SyncWarning {
    /// That side's dates are upload times (S3): date comparisons there mean
    /// little, and Size only is the safer choice.
    S3DatesAreUploadTimes {
        /// The side whose dates are upload times.
        side: SyncSide,
    },
    /// Copies that replace a NEWER target with an older source (a user's override,
    /// or a mirror). Shown first.
    OlderOverwritesNewer {
        /// How many copies do.
        count: u64,
    },
    /// Deletes on a side with no trash, which can't be taken back.
    PermanentDeletes {
        /// The side without a trash.
        side: SyncSide,
        /// How many entries go.
        count: u64,
    },
    /// Folders the walk couldn't read: their pairs are unknown, and the run
    /// leaves them alone.
    UnreadableFolders {
        /// How many folders, both sides together.
        count: u64,
    },
}

/// What the guards found: the plan runs only with no refusals.
// DEFAULT-OK: no refusals and no warnings is what an empty plan earns.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct GuardOutcome {
    /// What stops the run.
    pub refusals: Vec<GuardRefusal>,
    /// What the confirmation shows alongside.
    pub warnings: Vec<SyncWarning>,
}
