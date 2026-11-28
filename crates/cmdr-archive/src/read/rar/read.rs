//! Reading RAR entries: what a read can serve ([`plan`]), the reader
//! ([`serve`]: stored data, or compressed data through `decode.rs`), and the
//! one-pass subtree producer ([`stream_subtree`]).
//!
//! A read serves unencrypted data held whole in this volume, stored or
//! compressed, outside a solid group's later members. Everything else is
//! refused typed before a byte moves: an encrypted entry, a file split into the
//! next volume, a solid group's later member, and an entry of unknown size are
//! `Unsupported`; so are the algorithms `decode.rs` refuses by name, and its caps
//! are `TooLarge`. A hard link with no earlier regular file to point at, a solid
//! member with no group to continue, and a stored entry whose sizes disagree are
//! `Corrupt`.

use super::super::error::ArchiveError;
use super::super::extract::{SubtreeMember, SubtreeTx};
use super::super::reader::CHUNK_SIZE;
use super::super::source::ArchiveByteSource;
use super::checksum::Verifier;
use super::decode::{self, Codec, Unpacker};
use super::entry::{Entry, Kind};
use super::vint::corrupt;

/// What reading one entry streams.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Plan {
    /// A link that extracts to nothing: zero bytes.
    Nothing,
    /// The data of the entry at `index` (the entry itself, or a hard link's
    /// target): stored when `codec` is `None`, else unpacked through it.
    Data { index: usize, codec: Option<Codec> },
}

/// What reading the entry at `index` would stream, or the typed reason it can't.
pub(super) fn plan(entries: &[Entry], index: usize) -> Result<Plan, ArchiveError> {
    let entry = entries
        .get(index)
        .ok_or_else(|| corrupt("an entry index out of range"))?;
    match entry.kind {
        Kind::Symlink => Ok(Plan::Nothing),
        Kind::Dir => Err(ArchiveError::IsADirectory(entry.name.clone())),
        Kind::HardLink(None) => Err(corrupt("a hard link whose target isn't an earlier regular file")),
        // The walk resolved it to an earlier regular file, so this can't chain.
        Kind::HardLink(Some(target)) => data_plan(entries, target),
        Kind::File => data_plan(entries, index),
    }
}

fn data_plan(entries: &[Entry], index: usize) -> Result<Plan, ArchiveError> {
    let entry = entries
        .get(index)
        .ok_or_else(|| corrupt("an entry index out of range"))?;
    if entry.solid_orphan {
        return Err(corrupt("a solid member with no earlier member to continue"));
    }
    if entry.split_after {
        return Err(ArchiveError::Unsupported("a RAR file split across volumes".to_string()));
    }
    if entry.encryption.is_some() {
        return Err(ArchiveError::Unsupported("an encrypted RAR entry".to_string()));
    }
    // An unknown size lists as 0, and every consumer holds a read to the size
    // its listing promised (the copy engine fails a stream that runs past it),
    // so serving the real bytes would break that promise. libarchive refuses
    // these too.
    let Some(size) = entry.size else {
        return Err(ArchiveError::Unsupported("a RAR entry of unknown size".to_string()));
    };
    let codec = decode::codec(entry.method, entry.packed_size, size)?;
    match codec {
        // A stored entry's packed bytes ARE the file, so a size that disagrees
        // is a lie in the header; refusing it keeps a read from delivering more
        // (or less) than the listing promised.
        None if size != entry.packed_size => Err(corrupt("a stored entry whose packed and unpacked sizes differ")),
        Some(_) if entry.solid => Err(ArchiveError::Unsupported(
            "a later member of a RAR solid group".to_string(),
        )),
        codec => Ok(Plan::Data { index, codec }),
    }
}

/// Streams what `plan` says through `emit` in ≤ [`CHUNK_SIZE`] chunks, checksum
/// verified. `Ok(false)` when `emit` reported the consumer gone.
///
/// The checksum is checked BEFORE the entry's last chunk goes out, so a
/// corrupted entry that fits one chunk delivers nothing, and a longer one never
/// delivers its end.
pub(super) fn serve(
    source: &dyn ArchiveByteSource,
    entries: &[Entry],
    plan: Plan,
    mut emit: impl FnMut(Vec<u8>) -> bool,
) -> Result<bool, ArchiveError> {
    let Plan::Data { index, codec } = plan else {
        return Ok(true);
    };
    let entry = entries
        .get(index)
        .ok_or_else(|| corrupt("an entry index out of range"))?;
    // `plan` refused an unknown size.
    let size = entry.size.ok_or_else(|| corrupt("an entry of unknown size"))?;
    let mut verifier = Some(Verifier::new(entry.checksums));
    if size == 0 {
        verifier.take().map_or(Ok(()), Verifier::finish)?;
        return Ok(true);
    }
    let mut left = size;
    let mut verified = |chunk: Vec<u8>| -> Result<bool, ArchiveError> {
        left = left
            .checked_sub(chunk.len() as u64)
            .ok_or_else(|| corrupt("more data than the entry's size"))?;
        if let Some(verifier) = verifier.as_mut() {
            verifier.update(&chunk);
        }
        if left == 0 {
            verifier.take().map_or(Ok(()), Verifier::finish)?;
        }
        Ok(emit(chunk))
    };
    let mut packed = Packed {
        source,
        offset: entry.packed_offset,
        remaining: entry.packed_size,
    };
    match codec {
        None => copy_stored(&mut packed, &mut verified),
        Some(codec) => Unpacker::new(codec, size).unpack(&mut |buf| packed.read(buf), size, &mut verified),
    }
}

/// Streams stored data in ≤ [`CHUNK_SIZE`] chunks.
fn copy_stored(
    packed: &mut Packed<'_>,
    emit: &mut dyn FnMut(Vec<u8>) -> Result<bool, ArchiveError>,
) -> Result<bool, ArchiveError> {
    while packed.remaining > 0 {
        let mut chunk = vec![0u8; packed.remaining.min(CHUNK_SIZE as u64) as usize];
        let mut filled = 0;
        while filled < chunk.len() {
            filled += packed.read(&mut chunk[filled..])?;
        }
        if !emit(chunk)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// An entry's packed data in the archive file, read front to back.
struct Packed<'a> {
    source: &'a dyn ArchiveByteSource,
    offset: u64,
    remaining: u64,
}

impl Packed<'_> {
    /// Fills up to `buf.len()` bytes; `0` only once the data is used up. A file
    /// that ends first (a data area the header said runs past the end) is
    /// `Corrupt`.
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, ArchiveError> {
        let want = self.remaining.min(buf.len() as u64) as usize;
        if want == 0 {
            return Ok(0);
        }
        let n = self.source.read_at(self.offset, &mut buf[..want])?;
        if n == 0 {
            return Err(corrupt("an entry's data running past the end of the file"));
        }
        self.offset += n as u64;
        self.remaining -= n as u64;
        Ok(n)
    }
}

/// One-pass subtree extract: every member in `wanted` (each paired with the
/// entry index the tree kept for its path), in archive order.
///
/// Every member is planned BEFORE the first one is sent, so a subtree holding
/// one entry this reader can't serve fails typed without writing anything, and
/// no wanted member is ever skipped. Outside a solid group a member needs no
/// decoder state from the ones before it, so each is a seek and a read (plus a
/// decode of its own data); unwanted entries cost nothing. Hard links and file
/// copies go after the pass, each re-reading its target's data.
pub(super) fn stream_subtree(
    source: &dyn ArchiveByteSource,
    entries: &[Entry],
    wanted: Vec<(usize, SubtreeMember)>,
    tx: &SubtreeTx,
) {
    let mut planned = Vec::with_capacity(wanted.len());
    for (index, member) in wanted {
        match plan(entries, index) {
            Ok(plan) => planned.push((index, plan, member)),
            Err(err) => return tx.send_err(err),
        }
    }
    // Archive order for the entries read in place, then the links.
    planned.sort_by_key(|(index, _, _)| {
        let is_link = matches!(entries[*index].kind, Kind::HardLink(_));
        (is_link, *index)
    });
    for (_, plan, member) in planned {
        if !tx.send_member(member) {
            return;
        }
        match serve(source, entries, plan, |chunk| tx.send_chunk(chunk)) {
            Ok(true) => {}
            Ok(false) => return,
            Err(err) => return tx.send_err(err),
        }
    }
}
