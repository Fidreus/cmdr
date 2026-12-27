//! The direct-children sums a fresh full scan leaves behind as its rows go in, so its aggregate
//! doesn't read the whole table back.

use crate::indexing::store::EntryRow;
use std::collections::HashMap;

/// In-memory accumulation of direct children stats, built during InsertEntriesV2.
///
/// Eliminates the two expensive full-table-scan SQL queries in the aggregator
/// (`bulk_get_children_stats_by_id` and `bulk_get_child_dir_ids`) by tracking
/// the same information incrementally as entries are inserted.
pub(super) struct AccumulatorMaps {
    /// `parent_id -> (logical_size_sum, physical_size_sum, file_count, dir_count,
    /// has_symlinks_direct)`: direct children only. `has_symlinks_direct` is `true` if any
    /// direct child of `parent_id` is a symlink.
    pub(super) direct_stats: HashMap<i64, (u64, u64, u64, u64, bool)>,
    /// `parent_id -> Vec<child_dir_id>`: direct child directories only.
    pub(super) child_dirs: HashMap<i64, Vec<i64>>,
    /// Running count of entries inserted so far (for flushing progress).
    pub(super) entries_inserted: u64,
    /// Running count of rows the scan skipped on a UNIQUE `(parent_id,
    /// name_folded)` conflict (`INSERT OR IGNORE`). Summarized once per scan at
    /// `ComputeAllAggregates`; see `classify_skip_severity`.
    pub(super) entries_skipped: u64,
}

impl AccumulatorMaps {
    pub(super) fn new() -> Self {
        Self {
            direct_stats: HashMap::new(),
            child_dirs: HashMap::new(),
            entries_inserted: 0,
            entries_skipped: 0,
        }
    }

    /// Accumulate stats from a set of inserted entries. Accepts any iterator
    /// of `&EntryRow` so callers can pre-filter (skipping rows that lost a
    /// UNIQUE conflict during `INSERT OR IGNORE`) without an extra clone.
    pub(super) fn accumulate<'a>(&mut self, entries: impl IntoIterator<Item = &'a EntryRow>) {
        for entry in entries {
            self.entries_inserted += 1;
            let stats = self.direct_stats.entry(entry.parent_id).or_insert((0, 0, 0, 0, false));
            if entry.is_symlink {
                stats.4 = true;
            }
            if entry.is_directory {
                stats.3 += 1;
                self.child_dirs.entry(entry.parent_id).or_default().push(entry.id);
            } else {
                stats.0 += entry.logical_size.unwrap_or(0);
                stats.1 += entry.physical_size.unwrap_or(0);
                stats.2 += 1;
            }
        }
    }

    pub(super) fn clear(&mut self) {
        self.direct_stats.clear();
        self.child_dirs.clear();
        self.entries_inserted = 0;
        self.entries_skipped = 0;
    }
}
