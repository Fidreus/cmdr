//! The library's byte supply over an [`ArchiveByteSource`], and the one way to call the
//! library ([`ImageBytes::call`]).
//!
//! A mounted volume keeps the source it was mounted from, but an index outlives every
//! operation's source (a remote one closes its handle when its work ends). So the volumes
//! hold one [`ImageBytes`], and each operation binds ITS source to the thread it works on
//! ([`ImageBytes::bind`]). The library decodes on the caller's thread, so a read always
//! finds the source of the operation that asked.
//!
//! It's also where cancel works: every call asks whether its operation is still wanted, and so
//! does every read, of the file here and of the unpacked disk over it (`disk.rs`). A call that
//! goes long without either is that file's concern too.

use std::collections::HashMap;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};
use std::thread::{self, ThreadId};

use atlas_fs_core::error::{Error, IoContext, Result};
use atlas_fs_core::io::block::{BlockSource, check_range};
use cmdr_fs::ignore_poison::IgnorePoison;

use super::super::error::ArchiveError;
use super::super::source::ArchiveByteSource;
use super::{archive_error, damaged};

/// Whether the operation reading is still wanted.
pub(super) type StillWanted = Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Clone)]
struct Binding {
    source: Arc<dyn ArchiveByteSource>,
    wanted: StillWanted,
    /// The first read that failed since [`ImageBytes::call`] last looked.
    fault: Arc<Mutex<Option<ArchiveError>>>,
}

/// The image file's bytes, `size` of them, through whichever source the reading thread has
/// bound.
pub(super) struct ImageBytes {
    size: u64,
    bound: Mutex<HashMap<ThreadId, Binding>>,
}

impl ImageBytes {
    pub(super) fn new(size: u64) -> Self {
        Self {
            size,
            bound: Mutex::new(HashMap::new()),
        }
    }

    /// Reads on this thread come from `source` until the guard drops, and fail once
    /// `wanted` says no.
    pub(super) fn bind(self: &Arc<Self>, source: Arc<dyn ArchiveByteSource>, wanted: StillWanted) -> Bound {
        let thread = thread::current().id();
        let binding = Binding {
            source,
            wanted,
            fault: Arc::default(),
        };
        let before = self.bound.lock_ignore_poison().insert(thread, binding);
        Bound {
            bytes: Arc::clone(self),
            thread,
            before,
        }
    }

    /// Runs one call into the library, on a thread that has bound a source.
    ///
    /// - A panic in it is the image's bytes meeting a bug, so the image is refused as
    ///   damaged, ❌ never the app taken down.
    /// - A read that failed under it is the answer whatever the library made of it: it
    ///   turns some faults into an attribute that's missing, and a dropped connection must
    ///   ❌ never read as a file without one.
    pub(super) fn call<T>(&self, call: impl FnOnce() -> Result<T>) -> std::result::Result<T, ArchiveError> {
        let answer = catch_unwind(AssertUnwindSafe(|| {
            self.still_wanted()?;
            call()
        }));
        let fault = self
            .binding()
            .and_then(|binding| binding.fault.lock_ignore_poison().take());
        if let Some(fault) = fault {
            return Err(fault);
        }
        match answer {
            Ok(answer) => answer.map_err(archive_error),
            Err(_) => Err(damaged("the reader stopped on these bytes")),
        }
    }

    /// Fails once nobody waits for this thread's operation.
    pub(super) fn still_wanted(&self) -> Result<()> {
        match self.binding() {
            Some(binding) if !binding.is_wanted() => Err(self.refuse(ArchiveError::from(given_up()))),
            _ => Ok(()),
        }
    }

    /// Makes `error` the answer of the call this thread is in, and gives what the library is to
    /// be told meanwhile.
    pub(super) fn refuse(&self, error: ArchiveError) -> Error {
        if let Some(binding) = self.binding() {
            binding.fault.lock_ignore_poison().get_or_insert(error);
        }
        let context = IoContext::Read { offset: 0, len: 0 };
        Error::io(context, io::ErrorKind::Other.into())
    }

    fn binding(&self) -> Option<Binding> {
        self.bound.lock_ignore_poison().get(&thread::current().id()).cloned()
    }
}

fn given_up() -> io::Error {
    io::Error::other("nobody waits for this read any more")
}

impl Binding {
    fn is_wanted(&self) -> bool {
        (self.wanted)() && self.source.is_wanted()
    }

    fn fill(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let mut filled = 0;
        while filled < buf.len() {
            if !self.is_wanted() {
                return Err(given_up());
            }
            match self.source.read_at(offset + filled as u64, &mut buf[filled..]) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(read) => filled += read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

impl BlockSource for ImageBytes {
    fn len(&self) -> u64 {
        self.size
    }

    fn sector_size(&self) -> u32 {
        512
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<()> {
        check_range(offset, buf.len(), self.size)?;
        let len = u64::try_from(buf.len()).unwrap_or(u64::MAX);
        let context = IoContext::Read { offset, len };
        let Some(binding) = self.binding() else {
            return Err(Error::io(context, io::Error::other("no operation reads this image")));
        };
        binding.fill(offset, buf).map_err(|error| {
            let kind = error.kind();
            binding
                .fault
                .lock_ignore_poison()
                .get_or_insert(ArchiveError::from(error));
            Error::io(context, kind.into())
        })
    }
}

/// One operation's hold on its thread's reads.
pub(super) struct Bound {
    bytes: Arc<ImageBytes>,
    thread: ThreadId,
    before: Option<Binding>,
}

impl Drop for Bound {
    fn drop(&mut self) {
        let mut bound = self.bytes.bound.lock_ignore_poison();
        match self.before.take() {
            Some(before) => bound.insert(self.thread, before),
            None => bound.remove(&self.thread),
        };
    }
}
