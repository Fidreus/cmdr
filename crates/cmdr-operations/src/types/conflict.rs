//! The conflict vocabulary that crosses IPC: the policy, which clash an answer
//! names, what an answer did, and a comparison's start and refusal. A child of
//! `types` (its floor rule holds: it `use`s no engine sibling).

use serde::{Deserialize, Serialize};

/// How to handle conflicts when destination files already exist.
// DEFAULT-OK: the zero value is `Stop`, the most conservative policy there is — it asks
// the user instead of deciding for them.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ConflictResolution {
    /// Stop operation on first conflict (default behavior)
    #[default]
    Stop,
    /// Skip conflicting files, continue with others
    Skip,
    /// Overwrite all conflicts
    Overwrite,
    /// Rename conflicting files (append " (1)", " (2)", etc.)
    Rename,
    /// Overwrite only when the destination is strictly smaller than the source.
    /// All other conflicts (equal or larger destination, or unknown sizes) are skipped.
    OverwriteSmaller,
    /// Overwrite only when the destination is strictly older than the source.
    /// All other conflicts (equal or newer destination, or unknown timestamps) are skipped.
    OverwriteOlder,
}

/// Which clash an answer is for.
///
/// An operation raises many Stop-mode clashes over its life, one at a time, and
/// the answer to each one travels out through a broadcast event, past a person,
/// and back through IPC. That round trip can outlast the clash: by the time the
/// answer arrives the operation may already be parked on the NEXT one. Without
/// an identity the two are indistinguishable and the late answer silently
/// decides a question nobody was shown.
///
/// So every clash carries one. `ConflictSlot` mints it as it arms, the
/// `write-conflict` event carries it to every surface, and
/// `resolve_write_conflict` requires it back. Ids count from 1 per operation;
/// an answer is only ever matched against the slot of the operation it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(transparent)]
pub struct ConflictId(pub u64);

/// What the backend did with one answer to a Stop-mode conflict. Produced by
/// `conflict_slot::ConflictSlot::answer`.
///
/// `write-conflict` broadcasts to every webview, so several surfaces can render
/// the same prompt and each of them can be answered. Exactly one answer reaches
/// the parked operation (the slot hands out its sender once, under its lock);
/// this is how the surfaces that lost learn they lost, and can take their own
/// prompt down instead of believing they did something.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ConflictResolutionOutcome {
    /// This answer reached the parked operation, which carried on with it.
    Resolved,
    /// Somebody answered this conflict first. The operation carried on with
    /// THEIR answer; this one changed nothing.
    AlreadyResolved,
    /// This answer names a clash the operation has left behind. It was raised,
    /// it was settled (by an answer, an apply-to-all latch, or a cancel), and
    /// the operation has moved on — possibly onto a different clash, which this
    /// answer must NOT decide. Nothing changed.
    StaleAnswer,
    /// The operation is live but isn't waiting on a conflict: it hasn't raised
    /// one, or a cancel took the pending one away.
    NoPendingConflict,
    /// Nothing is registered under this operation id. It settled, it was
    /// cancelled, or it never existed.
    UnknownOperation,
}

/// A comparison of a clash's two files has started
/// (`Operations::compare_conflict`). Its progress and its verdict arrive as
/// `write-conflict-compare-progress` and `write-conflict-compared`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CompareStarted {
    /// The size both files share, when known: the progress events' total.
    pub total_bytes: Option<u64>,
}

/// Why `Operations::compare_conflict` started nothing. Nothing is read.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum CompareRefusal {
    /// Nothing is registered under this operation id.
    UnknownOperation,
    /// The operation is live but isn't parked on a clash.
    NoPendingConflict,
    /// The operation is parked on a DIFFERENT clash than the one named: the
    /// named one is over.
    StaleConflict,
    /// The clash isn't two plain files the engine can read: a folder, a link,
    /// an archive edit, or a refused name.
    NotComparable,
    /// This clash is already being compared.
    AlreadyRunning,
}

/// What the backend did with an answer to "these items are Locked, move them
/// anyway?". Produced by `locked_sources::answer_locked_sources`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum LockedSourcesAnswerOutcome {
    /// The move was waiting on this question and carries on with the answer.
    Answered,
    /// The operation is live but isn't asking: somebody answered first, or a
    /// cancel took the question away.
    NotAsking,
    /// Nothing is registered under this operation id.
    UnknownOperation,
}

/// What the backend did with "carry on without the sources that left".
/// Produced by `queued_sources::continue_without_gone_sources`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum SourcesGoneAnswerOutcome {
    /// The operation was waiting on this question and carries on with the
    /// sources that are still there.
    Continued,
    /// The operation is live but isn't asking: somebody answered first, or a
    /// cancel took the question away.
    NotAsking,
    /// Nothing is registered under this operation id.
    UnknownOperation,
}
