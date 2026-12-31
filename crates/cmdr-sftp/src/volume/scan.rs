//! What this backend hands the shared tree walk: one stat, one listing. The
//! walk itself, the batch loop, the conflict matcher, and the reasoning behind
//! all three: `cmdr_fs::volume::scan_walk`.
//!
//! ❗ Both methods are the backend's OWN read path, ❌ never a listing-cache
//! lookup. This backend has no watcher, so its `listing_watch_coverage` is
//! `None` and a cached listing is only as fresh as the last time somebody
//! looked. SMB's scan may consult the cache because its watcher backs the claim;
//! borrowing that shortcut here is how a pre-flight conflict scan misses a file
//! and a copy overwrites it.

use cmdr_fs::app_path::AppPath;
use cmdr_fs::entry::FileEntry;
use cmdr_fs::volume::scan_walk::{ScanSource, Walking};

use super::SftpVolume;
use super::mapping::lacks_kind_or_date;

impl ScanSource for SftpVolume {
    fn scan_stat<'a>(&'a self, path: &'a AppPath) -> Walking<'a, FileEntry> {
        Box::pin(async move { self.metadata_or_the_link_impl(path).await })
    }

    fn scan_list<'a>(&'a self, path: &'a AppPath) -> Walking<'a, Vec<FileEntry>> {
        Box::pin(async move { self.list_directory_impl(path, None, None).await })
    }

    /// Both read the same attributes, and a link says it's one.
    fn rows_answer_for_a_stat(&self) -> bool {
        true
    }

    fn shown_entry_count(&self, folder: &AppPath) -> Option<usize> {
        self.inner.host.listings().shown_entry_count(self.volume_id(), folder)
    }

    fn row_leaves_something_out(&self, row: &FileEntry) -> bool {
        lacks_kind_or_date(row)
    }
}
