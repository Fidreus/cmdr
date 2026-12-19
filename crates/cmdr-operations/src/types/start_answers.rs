//! What an operation answers by itself, because nobody will be there to ask:
//! the start config of an agent's operation (#1993), and the per-item skip
//! list it settles with.

use serde::{Deserialize, Serialize};

use super::ConflictResolution;
use super::KnownSize;

/// The answers an operation starts with, so it never parks on a person.
///
/// With no window there's nobody to answer a clash prompt, a Locked question, or
/// "carry on without the sources that left?", so an agent's start carries every
/// answer up front. Each question gets one fixed answer except a clash's, which
/// the caller picks from the two that destroy nothing:
///
/// - **A clash**: [`ClashAnswer`]. ❌ No `Stop` and no Overwrite family: neither
///   is representable here, and the start holds the config's policy to this one
///   (`WriteOperationConfig::held_to_its_answers`).
/// - **A folder meeting a folder** (a move): skipped as the clash it is, in the skip list as
///   `conflict` with a `folder` destination, instead of merged (a merge ends the undo,
///   `DirectoryMerge`), when `skips_folder_merges` says so (the default). Holds on one
///   filesystem, one volume, or a staged cross-filesystem move; a person's move merges as it
///   always did.
/// - **Locked items** (a move): left where they are, each in the skip list as
///   `locked`. ❌ Never unlocked: that's a person's consent.
/// - **Sources that left while queued**: carried on without, each in the skip
///   list as `sourceGone`.
/// - **A name the destination refuses**: skipped, in the skip list as
///   `nameRefused`.
/// - **A space shortfall**: refused (`SpaceShortfall::Refuse`), before anything
///   is written.
/// - **A link** the walk can't land as a link (any move that copies, a source that can't read its
///   target, a destination that can't hold or proves it can't, a copy inside one volume) is left
///   out and counted as `link`, decided per entry from its own type: an agent's transfer never
///   dereferences one inside a tree.
/// - **Protected entries** inside a copied, moved, or compressed folder, where they sit or where
///   they'd land: left out and counted as `protected`, where the host answers the
///   `ProtectedEntries` seam. A move that renames can't leave one out, so it refuses
///   (`WriteOperationError::HoldsProtected`) unless [`StartAnswers::carries_protected`].
///
/// Rides the config beside it, ❌ never the wire: `#[serde(skip)]` on both
/// configs, so no dialog can send it. `None` there is a person's operation,
/// which asks exactly as it always did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartAnswers {
    /// What a name already taken at the destination gets.
    pub on_clash: ClashAnswer,
    /// The caller was told this operation is fully rollbackable
    /// (`Operations::plan_reversibility` said `FullyRollbackable`), so it must
    /// do nothing beyond undo: each act that would end the undo is refused BEFORE
    /// it's made. A clash a staged cross-filesystem move meets while landing is
    /// left alone (its source stays, and the rows already journaled for it are
    /// taken back); a swap over an original and an in-place archive edit stop the
    /// operation with a taken-name refusal. What already ran stays journaled and
    /// rollbackable. Without it, an operation does what a person's would (bar
    /// a clash, which it skips or keeps both, and a folder merge, per `skips_folder_merges`) and
    /// says in its journal what it couldn't undo.
    pub requires_rollbackable: bool,
    /// A person agreed to a move that carries protected entries along whole (the
    /// question named them). Without it, a move that RENAMES walks its tree after
    /// admission and refuses `HoldsProtected` on the first protected entry, since a
    /// rename can't leave one out (`crate::carried_protected`). A copy, and a move
    /// that copies, leave protected entries out either way.
    pub carries_protected: bool,
    /// A person agreed to a transfer that lands entries in protected or autostart
    /// ground (the question said a folder merges into it). Without it, every entry
    /// is judged at its landing path (`ProtectedEntries::lands_protected`): a copy
    /// or a move that copies leaves a hit out, counted `protected`, and a move that
    /// renames refuses `HoldsProtected` before anything moved.
    pub lands_protected: bool,
    /// A folder meeting a same-named folder on a move is skipped as the clash it is, instead of
    /// merged (a merge ends the undo, `DirectoryMerge`). Explicit, ❌ never inferred from the
    /// answers existing: a windowless operation that isn't an agent's (a CLI, a scheduled job)
    /// merges as a person's move does, and says `false` here.
    pub skips_folder_merges: bool,
}

impl StartAnswers {
    /// Answers that skip every clash, promise nothing about undo, and carry
    /// nothing protected.
    #[must_use]
    pub const fn skipping_clashes() -> Self {
        Self {
            on_clash: ClashAnswer::Skip,
            requires_rollbackable: false,
            carries_protected: false,
            lands_protected: false,
            skips_folder_merges: true,
        }
    }
}

/// The two clash answers that destroy nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClashAnswer {
    /// Leave the item where it is; the one at the destination stays.
    Skip,
    /// Land the item under a free ` (1)` name beside the one already there
    /// (the engine's `Rename`).
    KeepBoth,
}

impl ClashAnswer {
    /// The engine policy this answer runs as.
    #[must_use]
    pub const fn policy(self) -> ConflictResolution {
        match self {
            Self::Skip => ConflictResolution::Skip,
            Self::KeepBoth => ConflictResolution::Rename,
        }
    }
}

/// How many skipped items a skip list names before it only counts.
pub(crate) const SKIP_LIST_CAP: usize = 100;

/// What an operation left out, item by item: the first [`SKIP_LIST_CAP`] with
/// their paths and why, and the count of every one.
///
/// Carried on `write-settled` for the transfers that keep one (copy, move,
/// compress), so an agent learns WHICH files stayed behind inside a folder, not
/// only how many (`files_skipped`). `None` there is an operation that keeps no
/// list, ❌ never "nothing skipped": that's `Some` with `total: 0`.
// DEFAULT-OK: the zero value is a list that hasn't met a skip yet, which is
// what every operation starts from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SkippedItems {
    /// At most [`SKIP_LIST_CAP`] items, in the order the operation skipped them.
    pub items: Vec<SkippedItem>,
    /// Every item skipped, named above or not: `total - items.len()` were
    /// skipped past the cap.
    pub total: u64,
}

/// One item an operation left out, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SkippedItem {
    /// The SOURCE item that stayed where it was, as the engine spells a path
    /// (`wire_paths::engine_text` for a native one, `failed_path_text` for a
    /// volume's).
    pub path: String,
    /// Why it stayed.
    pub reason: SkipCause,
}

/// Why an operation left an item out. Typed, ❌ never a sentence: whoever reads
/// it words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SkipCause {
    /// Something already had its name at the destination, and the clash
    /// resolved to Skip.
    Conflict {
        /// What's at the destination under that name.
        destination: DestinationEntry,
        /// Its size: a file's exact length, a folder's from the drive index
        /// (maybe only a floor). `None` when nothing can vouch for one.
        destination_size: Option<KnownSize>,
    },
    /// The host's protected-entries check named it (credentials, Cmdr's own
    /// data), so a copy or compress left it out.
    Protected,
    /// An agent's transfer meets a link it would have to follow (a move across volumes, or a
    /// destination that can't hold links), and never dereferences one inside a tree: it stays
    /// where it is.
    Link,
    /// A move found it Locked and left it in place.
    Locked,
    /// It left its folder while the operation waited in the queue.
    SourceGone,
    /// The destination can't store its name (too long, reserved, a character
    /// it can't hold).
    NameRefused,
}

/// What kind of entry stands at a clash's destination name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DestinationEntry {
    /// A file.
    File,
    /// A folder.
    Folder,
    /// A symlink, whatever it points at.
    Link,
    /// The destination wouldn't say.
    Unknown,
}

#[cfg(test)]
#[path = "start_answers_tests.rs"]
mod tests;
