//! Stopping a parse nobody waits for any more.
//!
//! A parse runs on the blocking pool, where dropping the future that asked for it stops
//! nothing. So a folder left while a big archive was opening went on reading the drive or
//! the server to the end. A source from [`WhileWaiting::of`] fails its reads once the
//! [`Waiting`] it came from is gone, and the parse ends with them.

use std::io;
use std::sync::{Arc, Weak};

use crate::ArchiveByteSource;

/// Held by whoever waits for a parse.
pub(super) struct Waiting(Arc<()>);

/// Makes sources that read only while the [`Waiting`] is held.
#[derive(Clone)]
pub(super) struct WhileWaiting(Weak<()>);

impl Waiting {
    pub(super) fn new() -> Self {
        Self(Arc::new(()))
    }

    pub(super) fn reads(&self) -> WhileWaiting {
        WhileWaiting(Arc::downgrade(&self.0))
    }
}

impl WhileWaiting {
    /// `inner` for a parse. ❌ Never for a source something keeps past the wait.
    pub(super) fn of(&self, inner: Arc<dyn ArchiveByteSource>) -> Arc<dyn ArchiveByteSource> {
        Arc::new(WantedSource {
            inner,
            waiting: self.clone(),
        })
    }
}

struct WantedSource {
    inner: Arc<dyn ArchiveByteSource>,
    waiting: WhileWaiting,
}

impl ArchiveByteSource for WantedSource {
    fn size(&self) -> u64 {
        self.inner.size()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        if self.waiting.0.strong_count() == 0 {
            // ❌ Not `Interrupted`: a reader retries that one.
            return Err(io::Error::other("nobody waits for this archive any more"));
        }
        self.inner.read_at(offset, buf)
    }

    fn sibling(&self, name: &str) -> io::Result<Option<Arc<dyn ArchiveByteSource>>> {
        Ok(self.inner.sibling(name)?.map(|part| self.waiting.of(part)))
    }

    fn modified_nanos(&self) -> Option<i128> {
        self.inner.modified_nanos()
    }

    fn stamp(&self) -> Option<cmdr_fs::file_identity::FileStamp> {
        self.inner.stamp()
    }

    fn still_as_opened(&self) -> io::Result<()> {
        self.inner.still_as_opened()
    }

    fn is_near(&self) -> bool {
        self.inner.is_near()
    }

    fn is_wanted(&self) -> bool {
        self.waiting.0.strong_count() > 0 && self.inner.is_wanted()
    }
}
