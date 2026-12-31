//! What this backend hands the shared tree walk: one walk for a stat, one
//! listing for a folder. The walk itself, the batch loop, and the conflict
//! matcher: `cmdr_fs::volume::scan_walk`.
//!
//! ❗ Both are the backend's OWN read path, ❌ never a listing-cache lookup:
//! with no watcher, `listing_watch_coverage` is `None` and a cached listing is
//! only as fresh as the last look.

use super::NfsVolume;
use cmdr_fs::app_path::AppPath;
use cmdr_fs::entry::FileEntry;
use cmdr_fs::volume::scan_walk::{ScanSource, Walking};

impl ScanSource for NfsVolume {
    fn scan_stat<'a>(&'a self, path: &'a AppPath) -> Walking<'a, FileEntry> {
        Box::pin(async move { self.get_metadata_impl(path).await })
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
}
