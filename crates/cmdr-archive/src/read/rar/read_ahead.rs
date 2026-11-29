//! The header walk's forward read-ahead window (`walk.rs`).
//!
//! **Read-ahead lives here, not on the source.** RAR headers sit at the FRONT,
//! interleaved with data, so a remote parent would pay one round trip per header
//! for an archive of many small files. The walk already owns a buffer for the
//! parser, so it fetches forward windows and parses every header a window holds.
//! The window adapts: it doubles (to [`MAX_WINDOW`]) while windows run out
//! mid-run of densely packed headers, and shrinks (to [`MIN_WINDOW`]) when a
//! data area longer than the window skips past it, so an archive of big files
//! costs a few KiB per header rather than a megabyte. A decorator on the volume's
//! source would see entry reads too (the same source serves both), and re-buffer
//! them. Each part of a multi-volume set gets a window of its own.

use super::super::error::ArchiveError;
use super::super::source::ArchiveByteSource;

/// The first window's size.
const FIRST_WINDOW: usize = 64 * 1024;
/// The window never shrinks below this (a few typical headers).
pub(super) const MIN_WINDOW: usize = 4 * 1024;
/// Nor grows past this.
pub(super) const MAX_WINDOW: usize = 1024 * 1024;

/// The forward read-ahead window over the source.
pub(super) struct ReadAhead<'a> {
    source: &'a dyn ArchiveByteSource,
    pub(super) size: u64,
    start: u64,
    buf: Vec<u8>,
    next_len: usize,
    /// Headers parsed out of the current window.
    served: usize,
}

impl<'a> ReadAhead<'a> {
    pub(super) fn new(source: &'a dyn ArchiveByteSource) -> Self {
        Self {
            source,
            size: source.size(),
            start: 0,
            buf: Vec::new(),
            next_len: FIRST_WINDOW,
            served: 0,
        }
    }

    pub(super) fn served_header(&mut self) {
        self.served += 1;
    }

    /// The bytes from `pos` on: at least `need` of them, or everything up to
    /// the end of the file when fewer remain.
    pub(super) fn at(&mut self, pos: u64, need: usize) -> Result<&[u8], ArchiveError> {
        let end = self.start + self.buf.len() as u64;
        let wanted_end = pos.saturating_add(need as u64).min(self.size);
        if pos < self.start || wanted_end > end {
            // How far past the window's end the walk moved on: zero for a
            // header straddling the end, `None` for a jump back.
            let gap = (pos >= self.start).then(|| pos.saturating_sub(end));
            self.refill(pos, need, gap)?;
        }
        let from = (pos - self.start) as usize;
        Ok(&self.buf[from.min(self.buf.len())..])
    }

    /// Fetches a new window at `pos`, resized by how the last one went: `gap`
    /// is how far past its end `pos` lies.
    fn refill(&mut self, pos: u64, need: usize, gap: Option<u64>) -> Result<(), ArchiveError> {
        if let Some(gap) = gap.filter(|_| !self.buf.is_empty()) {
            if gap >= self.next_len as u64 {
                // A data area longer than a window: headers are sparse here.
                self.next_len = (self.next_len / 4).max(MIN_WINDOW);
            } else if self.served > 1 {
                // The window ran out mid-run of headers: they're dense.
                self.next_len = (self.next_len * 2).min(MAX_WINDOW);
            }
        }
        let len = (self.next_len.max(need) as u64).min(self.size.saturating_sub(pos)) as usize;
        let mut buf = vec![0u8; len];
        let mut filled = 0;
        while filled < len {
            let n = self.source.read_at(pos + filled as u64, &mut buf[filled..])?;
            if n == 0 {
                break;
            }
            filled += n;
        }
        buf.truncate(filled);
        self.buf = buf;
        self.start = pos;
        self.served = 0;
        Ok(())
    }
}
