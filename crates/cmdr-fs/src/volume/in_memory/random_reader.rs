//! The in-memory volume's opt-in [`Volume::open_random_reader`](crate::volume::Volume::open_random_reader): a held reader
//! over a file's bytes as of the open, which counts its opens, reads, and
//! closes so a test can pin how a caller uses one (`with_random_readers`).

use super::{InMemoryContent, InMemoryVolume, shown};
use crate::app_path::AppPath;
use crate::ignore_poison::{IgnorePoison, RwLockIgnorePoison};
use crate::volume::{VolumeError, VolumeRandomReader};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// What every reader this volume handed out did, shared by them all.
// DEFAULT-OK: a fresh log has seen no reader yet, so every count is truly zero.
#[derive(Default)]
pub(super) struct RandomReaders {
    opened: AtomicUsize,
    closed: AtomicUsize,
    reads: Mutex<Vec<(u64, usize)>>,
}

/// A snapshot of [`InMemoryVolume::random_reader_log`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RandomReaderLog {
    /// Readers opened so far.
    pub opened: usize,
    /// Readers closed through [`VolumeRandomReader::close`] (a dropped one isn't).
    pub closed: usize,
    /// The `(offset, len)` of every read on any of them, in order.
    pub reads: Vec<(u64, usize)>,
}

struct InMemoryRandomReader {
    content: InMemoryContent,
    log: Arc<RandomReaders>,
}

impl VolumeRandomReader for InMemoryRandomReader {
    fn size(&self) -> u64 {
        self.content.len()
    }

    fn read_at(
        &self,
        offset: u64,
        len: usize,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, VolumeError>> + Send + '_>> {
        self.log.reads.lock_ignore_poison().push((offset, len));
        let bytes = self.content.read_at(offset, len);
        Box::pin(async move { Ok(bytes) })
    }

    fn close(self: Box<Self>) -> Pin<Box<dyn Future<Output = Result<(), VolumeError>> + Send>> {
        self.log.closed.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(()) })
    }
}

impl InMemoryVolume {
    /// Makes [`Volume::open_random_reader`](crate::volume::Volume::open_random_reader) answer with a held reader over the
    /// file's bytes as of the open (default: `NotSupported`, as most backends
    /// answer), logged in [`Self::random_reader_log`]. Stands in for SMB, the
    /// one backend that holds a handle open for positioned reads.
    pub fn with_random_readers(mut self) -> Self {
        self.random_readers = Some(Arc::new(RandomReaders::default()));
        self
    }

    /// What the readers [`Self::with_random_readers`] turned on did so far
    /// (all zero when it's off).
    pub fn random_reader_log(&self) -> RandomReaderLog {
        self.random_readers.as_ref().map_or(
            RandomReaderLog {
                opened: 0,
                closed: 0,
                reads: Vec::new(),
            },
            |log| RandomReaderLog {
                opened: log.opened.load(Ordering::SeqCst),
                closed: log.closed.load(Ordering::SeqCst),
                reads: log.reads.lock_ignore_poison().clone(),
            },
        )
    }

    /// The body of [`Volume::open_random_reader`](crate::volume::Volume::open_random_reader).
    pub(super) fn open_random_reader_impl(&self, path: &AppPath) -> Result<Box<dyn VolumeRandomReader>, VolumeError> {
        let Some(log) = &self.random_readers else {
            return Err(VolumeError::NotSupported);
        };
        let normalized = self.normalize(path).into_owned();
        let entries = self.entries.read_ignore_poison();
        let entry = entries
            .get(&normalized)
            .ok_or_else(|| VolumeError::NotFound(shown(&normalized)))?;
        if entry.metadata.is_directory {
            return Err(VolumeError::IsADirectory(shown(&normalized)));
        }
        log.opened.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(InMemoryRandomReader {
            content: entry
                .content
                .clone()
                .unwrap_or_else(|| InMemoryContent::bytes(Vec::new())),
            log: Arc::clone(log),
        }))
    }
}
