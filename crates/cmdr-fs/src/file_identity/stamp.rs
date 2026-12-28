//! Which state of a file a read saw, for a reader that keeps what it learned from the file.

use std::fs::{File, Metadata};
use std::path::Path;
use std::time::UNIX_EPOCH;

use super::platform;

/// A file's state as its metadata tells it, without reading a byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileStamp {
    size: u64,
    /// Nanoseconds since the Unix epoch, or `None` where the filesystem gives none.
    modified_nanos: Option<i128>,
    /// When the file's record last changed (`st_ctime`, Windows' `ChangeTime`). ❗ A download or a
    /// sync swaps a file in with the size and the date of the one before, and this moves then too.
    recorded_nanos: Option<i128>,
}

impl FileStamp {
    /// The state of the file at `path`, links followed.
    ///
    /// # Errors
    ///
    /// What `std::fs::metadata` gives.
    pub fn at(path: &Path) -> std::io::Result<Self> {
        let metadata = crate::disk::metadata(path)?;
        Ok(Self::new(&metadata, platform::recorded_nanos_at(path, &metadata)))
    }

    /// The state of an open file.
    ///
    /// # Errors
    ///
    /// What [`File::metadata`] gives.
    pub fn of_open(file: &File) -> std::io::Result<Self> {
        let metadata = file.metadata()?;
        Ok(Self::new(&metadata, platform::recorded_nanos_of_open(file, &metadata)))
    }

    fn new(metadata: &Metadata, recorded_nanos: Option<i128>) -> Self {
        Self {
            size: metadata.len(),
            modified_nanos: metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .and_then(|since| i128::try_from(since.as_nanos()).ok()),
            recorded_nanos,
        }
    }

    /// The stamp of a file on a server, whose listing gives a size and a date at most.
    pub fn as_listed(size: u64, modified_nanos: Option<i128>) -> Self {
        Self {
            size,
            modified_nanos,
            recorded_nanos: None,
        }
    }

    /// The modification date, in nanoseconds since the Unix epoch.
    pub fn modified_nanos(&self) -> Option<i128> {
        self.modified_nanos
    }

    /// Whether an OPEN file that had this stamp and has `now` was written to in between. A
    /// rename, a new attribute, or another file taking its name leaves the open one's bytes as
    /// they were, so the record's date doesn't count.
    pub fn was_written_by(&self, now: &Self) -> bool {
        (self.size, self.modified_nanos) != (now.size, now.modified_nanos)
    }
}
