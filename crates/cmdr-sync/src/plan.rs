//! Turns verdicts into actions: a [`SyncMode`](crate::model::SyncMode) gives each
//! pair its default [`PlanAction`](crate::model::PlanAction), and the user's
//! changes layer on top (`SyncItem::action` against `default_action`). Pure and
//! wasm-clean.
//!
//! The contract (S1):
//!
//! ```text
//! // The mode's choice for one verdict.
//! pub fn default_action(mode: SyncMode, verdict: Verdict) -> PlanAction
//!
//! // Fills `default_action` on every row and resets `action` to it.
//! pub fn plan(pairs: &mut SyncPairs, mode: SyncMode)
//!
//! // A user's change to one row, refused when the action can't apply (copying a
//! // side that has no entry, deleting on a side the mode never touches).
//! pub fn set_action(pairs: &mut SyncPairs, item: ItemId, action: PlanAction)
//!     -> Result<(), ActionRefusal>
//! ```
//!
//! Invariants, each a proptest:
//!
//! - `CompareOnly` plans nothing; `BothWays` and `UpdateRight` never delete;
//!   `UpdateRight` and `MirrorRight` never write the left.
//! - Idempotent: running a plan and classifying again plans nothing.
//! - A one-sided folder's action covers its subtree, and its rows agree with it;
//!   a child the user skips keeps its folder from being deleted.
//! - An unknown or pending pair is `Undecided` in a mode that would act on it,
//!   ❌ never a guess.
