//! Self-extracting RAR: a Windows `.exe` stub with a RAR archive appended.
//!
//! An `.exe` is a plain file everywhere until a probe says otherwise, because only
//! its bytes can tell (`cmdr_fs::archive_format::sniffed_format_for_name`). This
//! module is the probe and what it leaves behind:
//!
//! - [`find_sfx_offset`] scans the first [`SFX_SCAN_LIMIT`] bytes for a RAR 5 or
//!   RAR 4 signature, then REQUIRES the archive to parse from there, so a fake
//!   marker in the stub (or one inside the stub's own data) never routes.
//! - [`OffsetSource`] presents the bytes from that offset on as an archive that
//!   starts at zero, so the RAR parser and every entry read run unchanged: SFX
//!   reuses [`ArchiveFormat::Rar`], read-only like every RAR.
//! - [`sniff`] asks the HOST whether it already knows the file's verdict for its current
//!   `(size, mtime)` before reading anything, and reports what it found, so the host
//!   remembers it (it owns the cache: this crate keeps no state of its own).
//!
//! Why 1 MiB: the stubs of real SFX installers (WinRAR's own stub is tens of KiB,
//! third-party ones can carry a few hundred KiB of resources) put the archive near
//! the front, and a plain `.exe` (the common case, a miss) must cost a bounded
//! read, never a walk over a multi-gigabyte installer. A signature that starts past
//! the bound is not found: such a file stays a plain file, the safe side to err.
//! `DETAILS.md` § "Self-extracting RAR".

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::read::{ArchiveByteSource, ArchiveError, ArchiveFormat, ArchiveIndex};

/// How far into the file a RAR signature may START and still count: 1 MiB.
pub const SFX_SCAN_LIMIT: u64 = 1024 * 1024;

/// The longest signature (RAR 5's eight bytes).
const LONGEST_SIGNATURE: usize = 8;

/// How many signature hits are tried as an archive start, in file order. A stub
/// that carries RAR-looking bytes of its own (an unpacker linking a RAR library)
/// can hold a few; more than this is noise, and bounds the parse work a hostile
/// file can ask for.
const MAX_PARSE_ATTEMPTS: usize = 4;

/// The bytes of `inner` from `offset` on, as an archive that starts at zero.
///
/// Opens no siblings: a self-extracting archive is one file, and a multi-volume set
/// asks for parts named after the archive, which an `.exe` has none of.
pub(crate) struct OffsetSource {
    inner: Arc<dyn ArchiveByteSource>,
    offset: u64,
}

impl OffsetSource {
    /// `inner`'s bytes from `offset`.
    pub(crate) fn new(inner: Arc<dyn ArchiveByteSource>, offset: u64) -> Self {
        Self { inner, offset }
    }
}

impl ArchiveByteSource for OffsetSource {
    fn size(&self) -> u64 {
        self.inner.size().saturating_sub(self.offset)
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        match self.offset.checked_add(offset) {
            Some(at) => self.inner.read_at(at, buf),
            None => Ok(0),
        }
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
        self.inner.is_wanted()
    }
}

/// Whether `bytes` starts with a complete RAR 5 or RAR 4 signature.
fn signature_at(bytes: &[u8]) -> bool {
    use crate::boundary::{RAR4_SIGNATURE, RAR5_SIGNATURE};
    bytes.starts_with(RAR5_SIGNATURE) || bytes.starts_with(RAR4_SIGNATURE)
}

/// The probe window: the file's first [`SFX_SCAN_LIMIT`] bytes plus one signature's worth,
/// read in ONE request (a remote parent answers one round trip, a local file one `pread`;
/// the loop only covers a source that returns short). A signature that STARTS within the
/// limit then lies whole inside it.
fn read_window(source: &dyn ArchiveByteSource) -> io::Result<Vec<u8>> {
    let len = source.size().min(SFX_SCAN_LIMIT + LONGEST_SIGNATURE as u64);
    let mut window = vec![0u8; usize::try_from(len).unwrap_or(0)];
    let mut filled = 0;
    while filled < window.len() {
        let read = source.read_at(filled as u64, &mut window[filled..])?;
        if read == 0 {
            break;
        }
        filled += read;
    }
    window.truncate(filled);
    Ok(window)
}

/// Every RAR signature that starts within [`SFX_SCAN_LIMIT`], in file order.
fn signature_offsets(window: &[u8]) -> Vec<u64> {
    (0..window.len().min(SFX_SCAN_LIMIT as usize))
        .filter(|at| window[*at] == b'R' && signature_at(&window[*at..]))
        .map(|at| at as u64)
        .collect()
}

/// Whether the archive that would start at `offset` really parses. A header-encrypted
/// one answers "needs a password", which is an archive too.
fn parses_from(source: &Arc<dyn ArchiveByteSource>, offset: u64, name: &str) -> bool {
    let shifted: Arc<dyn ArchiveByteSource> = Arc::new(OffsetSource::new(Arc::clone(source), offset));
    matches!(
        ArchiveIndex::parse_named(shifted, ArchiveFormat::Rar, None, name, None),
        Ok(_) | Err(ArchiveError::Encrypted | ArchiveError::WrongPassword)
    )
}

/// The offset of the RAR archive appended to the file `source` reads, or `None`
/// when there isn't one (a plain `.exe`, a fake marker, a signature past
/// [`SFX_SCAN_LIMIT`], a truncated archive, or a read fault: all leave the file a
/// plain one). Blocking: reads on the caller's thread.
pub(crate) fn find_sfx_offset(source: &Arc<dyn ArchiveByteSource>, name: &str) -> Option<u64> {
    let window = read_window(source.as_ref()).ok()?;
    signature_offsets(&window)
        .into_iter()
        .take(MAX_PARSE_ATTEMPTS)
        .find(|offset| parses_from(source, *offset, name))
}

/// What the host remembers about a file at its current `(size, mtime)`: `Some(Some(offset))` for
/// an archive, `Some(None)` for a plain file it already scanned, `None` for never scanned.
pub type KnownVerdict = Arc<dyn Fn(u64, Option<i128>) -> Option<Option<u64>> + Send + Sync>;

/// The verdict for a file of this `size` and `mtime`: what `known` remembers, else read through
/// `open` (called only on a miss). Blocking. `None` when the file can't be opened right now:
/// undecided, so the host remembers nothing.
pub(crate) fn sniff(
    size: u64,
    mtime_nanos: Option<i128>,
    name: &str,
    known: &KnownVerdict,
    open: &dyn Fn() -> io::Result<Arc<dyn ArchiveByteSource>>,
) -> Option<SfxSniff> {
    if let Some(offset) = known(size, mtime_nanos) {
        return Some(SfxSniff {
            offset,
            bytes_read: 0,
            cached: true,
            size,
            mtime_nanos,
        });
    }
    let counted = Arc::new(AtomicU64::new(0));
    let source: Arc<dyn ArchiveByteSource> = Arc::new(CountingSource {
        inner: open().ok()?,
        bytes: Arc::clone(&counted),
    });
    let offset = find_sfx_offset(&source, name);
    Some(SfxSniff {
        offset,
        bytes_read: counted.load(Ordering::Relaxed),
        cached: false,
        size,
        mtime_nanos,
    })
}

/// What one probe found, for the host to act on and log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SfxSniff {
    /// Where the appended RAR archive starts, or `None` for a plain file.
    pub offset: Option<u64>,
    /// How many bytes the probe read from the file (the window and the parse's reads);
    /// zero when the verdict was already remembered.
    pub bytes_read: u64,
    /// Whether the host already knew the verdict, so nothing was read.
    pub cached: bool,
    /// The file's size when probed: the host's cache key, with `mtime_nanos`.
    pub size: u64,
    /// The file's modification time when probed.
    pub mtime_nanos: Option<i128>,
}

/// Counts the bytes a source hands out, so a probe can say what it cost.
struct CountingSource {
    inner: Arc<dyn ArchiveByteSource>,
    bytes: Arc<AtomicU64>,
}

impl ArchiveByteSource for CountingSource {
    fn size(&self) -> u64 {
        self.inner.size()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read_at(offset, buf)?;
        self.bytes.fetch_add(read as u64, Ordering::Relaxed);
        Ok(read)
    }

    fn modified_nanos(&self) -> Option<i128> {
        self.inner.modified_nanos()
    }
}

#[cfg(test)]
#[path = "sfx_test.rs"]
mod sfx_test;
