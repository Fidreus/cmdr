//! Reading RAR entries: what a read can serve ([`plan`]), the stored-data reader
//! ([`serve`]), and the one-pass subtree producer ([`stream_subtree`]).
//!
//! Today a read serves STORED (method 0), unencrypted data held whole in this
//! volume. Everything else is refused typed before a byte moves: compressed
//! data, an encrypted entry, and a file split into the next volume are
//! `Unsupported` until their decoder lands; a hard link with no earlier regular
//! file to point at and a solid member with no group to continue are `Corrupt`.

use super::super::error::ArchiveError;
use super::super::extract::{SubtreeMember, SubtreeTx};
use super::super::reader::CHUNK_SIZE;
use super::super::source::ArchiveByteSource;
use super::checksum::Verifier;
use super::entry::{Entry, Kind, Method};
use super::vint::corrupt;

/// What reading one entry streams.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Plan {
    /// A link that extracts to nothing: zero bytes.
    Nothing,
    /// The stored data of the entry at this index (the entry itself, or a hard
    /// link's target).
    Stored(usize),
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
    if entry.method != Method::Stored {
        return Err(ArchiveError::Unsupported("a compressed RAR entry".to_string()));
    }
    // A stored entry's packed bytes ARE the file, so a size that disagrees is a
    // lie in the header; refusing it keeps a read from delivering more (or less)
    // than the listing promised. An unknown size lists as 0, so serving the
    // packed bytes would break that promise too, until a decoder learns to tell.
    match entry.size {
        None => Err(ArchiveError::Unsupported("a RAR entry of unknown size".to_string())),
        Some(size) if size != entry.packed_size => {
            Err(corrupt("a stored entry whose packed and unpacked sizes differ"))
        }
        Some(_) => Ok(Plan::Stored(index)),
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
    let Plan::Stored(index) = plan else {
        return Ok(true);
    };
    let entry = entries
        .get(index)
        .ok_or_else(|| corrupt("an entry index out of range"))?;
    let mut verifier = Some(Verifier::new(entry.checksums));
    let mut offset = entry.packed_offset;
    let mut remaining = entry.packed_size;
    if remaining == 0 {
        verifier.take().map_or(Ok(()), Verifier::finish)?;
        return Ok(true);
    }
    while remaining > 0 {
        let want = remaining.min(CHUNK_SIZE as u64) as usize;
        let mut chunk = vec![0u8; want];
        read_exact_at(source, offset, &mut chunk)?;
        offset += want as u64;
        remaining -= want as u64;
        if let Some(verifier) = verifier.as_mut() {
            verifier.update(&chunk);
        }
        if remaining == 0 {
            verifier.take().map_or(Ok(()), Verifier::finish)?;
        }
        if !emit(chunk) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Fills `buf` from `offset`, or `Corrupt` when the file ends first (a data
/// area the header said runs past the end).
fn read_exact_at(source: &dyn ArchiveByteSource, offset: u64, buf: &mut [u8]) -> Result<(), ArchiveError> {
    let mut filled = 0;
    while filled < buf.len() {
        let n = source.read_at(offset + filled as u64, &mut buf[filled..])?;
        if n == 0 {
            return Err(corrupt("an entry's data running past the end of the file"));
        }
        filled += n;
    }
    Ok(())
}

/// One-pass subtree extract: every member in `wanted` (each paired with the
/// entry index the tree kept for its path), in archive order.
///
/// Every member is planned BEFORE the first one is sent, so a subtree holding
/// one entry this reader can't serve fails typed without writing anything, and
/// no wanted member is ever skipped. Stored data needs no decoder state, so each
/// member is a seek and a read; unwanted entries cost nothing. Hard links and
/// file copies go after the pass, each re-reading its target's stored bytes.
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
