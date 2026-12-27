//! Counting mutations: the process-wide generation the search index compares itself with, and
//! each writer's own tally of what it did.

#[cfg(test)]
use cmdr_fs::ignore_poison::IgnorePoison;
use std::sync::atomic::{AtomicU64, Ordering};

/// Monotonically increasing generation counter, bumped on every mutation
/// (`InsertEntriesV2`, `UpsertEntryV2`, `DeleteEntryById`, `DeleteSubtreeById`,
/// `TruncateData`) of the **search-feeding** index only. The search index stores
/// the generation it was loaded at; a mismatch triggers a background reload.
/// Initialized to 1 (not 0) to avoid ambiguity with a freshly constructed
/// search index.
///
/// Search is single-volume by construction (D7): `search/index.rs` loads exactly
/// one in-memory `SearchIndex` off `root`'s DB. So ONLY `root`'s writer ticks this
/// — an SMB/MTP writer mutating its own DB must not invalidate the root search
/// index it doesn't feed (that would thrash a reload of the whole root index on
/// every NAS/phone change-notify event). The gate lives in
/// [`MutationTracker::bump`], the single point of policy; see `lifecycle/state.rs`'s
/// `feeds_search` plumbing and `indexing/DETAILS.md` § "Search stays single-volume".
pub(crate) static WRITER_GENERATION: AtomicU64 = AtomicU64::new(1);

/// Per-writer mutation bookkeeping passed down through the handler functions.
///
/// Bundles the per-writer `counter` (test-only "did THIS writer mutate?" probe,
/// immune to other concurrent writers in the same test binary) with the
/// `feeds_search` flag that decides whether a mutation also bumps the global
/// [`WRITER_GENERATION`]. Only the search-feeding (root) writer sets
/// `feeds_search`, so a non-root mutation ticks just its own counter and leaves
/// the root search index's generation untouched.
pub(super) struct MutationTracker {
    counter: AtomicU64,
    feeds_search: bool,
    /// Per-writer count of `DeleteEntryById` messages processed. Test-only probe
    /// for the removal-storm coalescing tests, whose pre- and post-fix DB END
    /// states are identical (rows end up gone either way) — the behavior only
    /// shows at the MESSAGE level (per-file deletes vs one coalesced rescan). A
    /// per-writer counter (like [`counter`](Self::counter)) is immune to other
    /// concurrent writers in the same test binary; a global `DEBUG_STATS` counter
    /// would be racy under `cargo test`'s threaded execution.
    delete_entry_count: AtomicU64,
    /// Per-writer count of `DeleteSubtreeById` messages processed (see
    /// [`delete_entry_count`](Self::delete_entry_count)).
    delete_subtree_count: AtomicU64,
    /// Per-writer count of times THIS writer bumped the global [`WRITER_GENERATION`]
    /// (i.e. processed a search-feeding mutation). Test-only probe: the
    /// search-isolation tests assert on this instead of a before/after read of the
    /// process-global `WRITER_GENERATION`, which flakes under `cargo test` (every
    /// other spawned ROOT writer bumps the shared generation). See DETAILS §
    /// "Test isolation".
    #[cfg(test)]
    global_generation_bumps: AtomicU64,
    /// Test-only capture of every `EmitDirUpdated` message's paths, in send
    /// order. Lets the rescan completion-emit test assert the rescan-completion
    /// refresh rides the writer AFTER the reconcile's writes, carrying the root
    /// plus its ancestor chain — without a real `AppHandle` (the production emit
    /// is `AppHandle`-gated, a no-op in tests). Gated off entirely in release
    /// builds so the emit path stays allocation-free there.
    #[cfg(test)]
    emitted_paths: std::sync::Mutex<Vec<Vec<String>>>,
}

impl MutationTracker {
    pub(super) fn new(feeds_search: bool) -> Self {
        Self {
            counter: AtomicU64::new(0),
            feeds_search,
            delete_entry_count: AtomicU64::new(0),
            delete_subtree_count: AtomicU64::new(0),
            #[cfg(test)]
            global_generation_bumps: AtomicU64::new(0),
            #[cfg(test)]
            emitted_paths: std::sync::Mutex::new(Vec::new()),
        }
    }

    /// Record a mutation: always tick the per-writer counter; tick the global
    /// search generation only when this writer feeds the search index (root).
    #[inline]
    pub(super) fn bump(&self) {
        self.counter.fetch_add(1, Ordering::Relaxed);
        if self.feeds_search {
            WRITER_GENERATION.fetch_add(1, Ordering::Relaxed);
            #[cfg(test)]
            self.global_generation_bumps.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Tick the per-writer `DeleteEntryById` probe (test observability).
    #[inline]
    pub(super) fn record_delete_entry(&self) {
        self.delete_entry_count.fetch_add(1, Ordering::Relaxed);
    }

    /// Tick the per-writer `DeleteSubtreeById` probe (test observability).
    #[inline]
    pub(super) fn record_delete_subtree(&self) {
        self.delete_subtree_count.fetch_add(1, Ordering::Relaxed);
    }

    /// Record an `EmitDirUpdated` message's paths (test observability).
    #[cfg(test)]
    pub(super) fn record_emit(&self, paths: &[String]) {
        self.emitted_paths.lock_ignore_poison().push(paths.to_vec());
    }

    /// Every `EmitDirUpdated` message's paths, in send order (test-only).
    #[cfg(test)]
    pub(super) fn emitted_paths(&self) -> Vec<Vec<String>> {
        self.emitted_paths.lock_ignore_poison().clone()
    }

    /// The per-writer mutation count (test-only observable).
    #[cfg(test)]
    pub(super) fn count(&self) -> u64 {
        self.counter.load(Ordering::Relaxed)
    }

    /// How many times THIS writer bumped the global `WRITER_GENERATION` (see the
    /// [`global_generation_bumps`](Self::global_generation_bumps) field; test-only).
    #[cfg(test)]
    pub(super) fn global_generation_bumps(&self) -> u64 {
        self.global_generation_bumps.load(Ordering::Relaxed)
    }

    /// The per-writer `DeleteEntryById` / `DeleteSubtreeById` counts (test-only).
    #[cfg(test)]
    pub(super) fn delete_counts(&self) -> (u64, u64) {
        (
            self.delete_entry_count.load(Ordering::Relaxed),
            self.delete_subtree_count.load(Ordering::Relaxed),
        )
    }
}
