//! One entry's packed data as a read sees it: front to back across its segments
//! (one per part of a multi-volume set it's stored in), decrypted on the way when
//! it's encrypted, each part's own packed checksum checked as it passes. The
//! decoders (`decode.rs`) and the stored-data copy (`read.rs`) pull from it.

use super::super::error::ArchiveError;
use super::checksum::Verifier;
use super::crypto::{BLOCK, Cbc};
use super::entry::{Entry, Segment};
use super::vint::corrupt;
use super::volumes::Parts;

/// An entry's packed data, read front to back across its segments and
/// decrypted on the way when it's encrypted. The packed bytes of every part but
/// a split file's last are checked against that part's own checksums as they
/// pass.
pub(super) struct Packed<'a> {
    parts: &'a Parts<'a>,
    segments: &'a [Segment],
    /// The segment being read, and where in its part.
    at: usize,
    offset: u64,
    left_in_segment: u64,
    /// The packed bytes left, every segment's together.
    remaining: u64,
    /// The current segment's packed checksums, when it has its own.
    segment_check: Option<Verifier>,
    /// AES-CBC over the data, continuing block to block (and part to part).
    /// `read::plan` made sure the data is whole blocks, so each read hands out
    /// whole blocks.
    cipher: Option<Cbc>,
    /// Decrypted bytes of a block a short buffer couldn't take.
    spare: Vec<u8>,
}

impl<'a> Packed<'a> {
    /// `entry`'s packed data in `parts`, decrypted through `cipher` when it's
    /// encrypted.
    pub(super) fn new(parts: &'a Parts<'a>, entry: &'a Entry, cipher: Option<Cbc>) -> Self {
        let mut packed = Self {
            parts,
            segments: &entry.segments,
            at: 0,
            offset: 0,
            left_in_segment: 0,
            remaining: entry.packed_size,
            segment_check: None,
            cipher,
            spare: Vec::new(),
        };
        packed.enter(0);
        packed
    }

    /// Starts reading the segment at `at`.
    fn enter(&mut self, at: usize) {
        self.at = at;
        let segment = self.segments.get(at);
        self.offset = segment.map_or(0, |segment| segment.offset);
        self.left_in_segment = segment.map_or(0, |segment| segment.len);
        // Plain checksums of the stored (for encrypted data, still encrypted)
        // bytes, never tweaked: only the last part's header carries the
        // tweak flag, for the whole file's.
        self.segment_check = segment.and_then(|segment| segment.packed).map(Verifier::new);
    }

    /// Moves past a used-up segment, checking its packed bytes. `false` when
    /// it was the last.
    fn next_segment(&mut self) -> Result<bool, ArchiveError> {
        if let Some(check) = self.segment_check.take() {
            check.finish()?;
        }
        if self.at + 1 >= self.segments.len() {
            return Ok(false);
        }
        self.enter(self.at + 1);
        Ok(true)
    }
}

impl Packed<'_> {
    /// Fills up to `buf.len()` bytes; `0` only once the data is used up. A file
    /// that ends first (a data area the header said runs past the end) is
    /// `Corrupt`.
    pub(super) fn read(&mut self, buf: &mut [u8]) -> Result<usize, ArchiveError> {
        if !self.spare.is_empty() {
            let n = self.spare.len().min(buf.len());
            buf[..n].copy_from_slice(&self.spare[..n]);
            self.spare.drain(..n);
            return Ok(n);
        }
        if self.cipher.is_none() {
            return self.read_raw(buf);
        }
        let whole = (self.remaining.min(buf.len() as u64) as usize) / BLOCK * BLOCK;
        if whole == 0 {
            if self.remaining == 0 || buf.is_empty() {
                return Ok(0);
            }
            // A buffer shorter than a block: decrypt one and keep the rest.
            let mut block = [0u8; BLOCK];
            self.fill(&mut block)?;
            let n = buf.len();
            buf.copy_from_slice(&block[..n]);
            self.spare = block[n..].to_vec();
            return Ok(n);
        }
        self.fill(&mut buf[..whole])?;
        Ok(whole)
    }

    /// Fills `buf` (whole blocks) and decrypts it.
    fn fill(&mut self, buf: &mut [u8]) -> Result<(), ArchiveError> {
        let mut filled = 0;
        while filled < buf.len() {
            match self.read_raw(&mut buf[filled..])? {
                0 => return Err(corrupt("encrypted data that isn't whole AES blocks")),
                n => filled += n,
            }
        }
        if let Some(cipher) = self.cipher.as_mut() {
            cipher.decrypt(buf);
        }
        Ok(())
    }

    fn read_raw(&mut self, buf: &mut [u8]) -> Result<usize, ArchiveError> {
        while self.left_in_segment == 0 {
            if self.remaining == 0 || buf.is_empty() || !self.next_segment()? {
                return Ok(0);
            }
        }
        let want = self.left_in_segment.min(buf.len() as u64) as usize;
        let volume = self.segments[self.at].volume;
        let n = self.parts.read_at(volume, self.offset, &mut buf[..want])?;
        if n == 0 {
            return Err(corrupt("an entry's data running past the end of the file"));
        }
        if let Some(check) = self.segment_check.as_mut() {
            check.update(&buf[..n]);
        }
        self.offset += n as u64;
        self.left_in_segment -= n as u64;
        self.remaining -= n as u64;
        // The last byte of a part's run settles its checksum before any of it
        // can decode into delivered bytes past the next read.
        if self.left_in_segment == 0 {
            self.next_segment()?;
        }
        Ok(n)
    }
}
