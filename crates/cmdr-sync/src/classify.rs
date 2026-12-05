//! Pairs two trees by name and gives each pair a [`Verdict`](crate::model::Verdict).
//! Pure and wasm-clean: ⇧F2 (`cmdr-listing`'s `compare.rs`, built for the browser
//! demo) classifies through the same rules, so its oracle tests in
//! `compare_test.rs` hold this module to them.
//!
//! The contract (S1):
//!
//! ```text
//! // One pair of files, the rule ⇧F2 and the tree share. Times shift by
//! // `time_offset_secs` (right side), then compare within `tolerance_secs`, and
//! // with `ignore_hour_shift` also within 3600 ± tolerance. A missing size or
//! // time the rule needs is `Unknown`, never a guess.
//! pub fn compare_files(left: &SyncNode, right: &SyncNode, options: &CompareOptions) -> Verdict
//!
//! // Both trees, depth-first pre-order, folder rows before their subtrees.
//! pub fn classify(left: &SyncTree, right: &SyncTree, options: &CompareOptions) -> SyncPairs
//!
//! // A content pass's answer for one `ContentPending` row: `Equal`, `Differs`,
//! // or `Unknown`.
//! pub fn apply_content(pairs: &mut SyncPairs, item: ItemId, outcome: ContentOutcome)
//! ```
//!
//! Rules every implementation keeps:
//!
//! - **Names pair as ⇧F2's `Counterparts` does**: the exact spelling first, else a
//!   folded match (`cmdr_fs::name_fold::fold_name`: NFC and case), which counts
//!   only when the folded key is unique on BOTH sides.
//! - **A folder one side couldn't read ([`ChildState`](crate::model::ChildState)
//!   other than `Read`) makes every pair under it `Unknown`**, ❌ never `LeftOnly` /
//!   `RightOnly`: that would plan a mirror's deletes against files nobody saw.
//! - Two folders pair as `Equal` (folder dates aren't compared); a file against a
//!   folder or symlink is `TypeConflict`, and the subtree under the folder side
//!   is one-sided.
//! - The filter ([`NameFilter`](crate::model::NameFilter)) applies here, so typing
//!   one re-classifies without re-walking.
