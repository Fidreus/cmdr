//! RAR reading (read-only, forever): our own sans-IO container parser over the
//! shared byte-source seam, the shared tree builder on top, and per-entry reads.
//! `CLAUDE.md` holds the must-knows, `DETAILS.md` the format notes, what reads
//! today, and the fixtures.
//!
//! - `vint.rs` + `v5.rs`: RAR 5 headers from byte slices; no I/O.
//! - `walk.rs`: the header walk through an [`ArchiveByteSource`], with its
//!   read-ahead, producing version-neutral `entry.rs` entries.
//! - `read.rs`: what a read of an entry can serve, the stored-data reader, and
//!   the one-pass subtree producer. `checksum.rs`: CRC32 and BLAKE2sp.

use std::collections::HashMap;
use std::sync::Arc;

use cmdr_fs::rt::Runtime;

use super::error::ArchiveError;
use super::extract::{SubtreeMember, SubtreeTx};
use super::raw::{MAX_TREE_NODES, RawEntry};
use super::reader::ArchiveEntryReader;
use super::source::ArchiveByteSource;

mod checksum;
mod entry;
mod read;
mod v5;
mod vint;
mod walk;

#[cfg(test)]
mod fixture_patches;
#[cfg(test)]
mod golden;
#[cfg(test)]
mod golden_test;
#[cfg(test)]
mod hostile_test;
#[cfg(test)]
mod oracle_expectations;
#[cfg(test)]
mod oracle_test;
#[cfg(test)]
pub(crate) mod test_builder;

use entry::{Entry, Kind};

/// The RAR entry store: every entry the walk found (archive order), and the
/// entry index the tree kept for each readable path (the later of two
/// duplicates, as `build_index` keeps it).
pub(super) struct RarStore {
    entries: Arc<Vec<Entry>>,
    files: HashMap<String, usize>,
}

/// Every entry a parse found, opaque outside this module: the store's half of
/// a parse, which `index.rs` pairs with the tree's handle map.
pub(super) struct ParsedEntries(Arc<Vec<Entry>>);

/// A parse: the format-neutral entry list, each entry paired with its index,
/// plus the entries themselves for the store.
pub(super) type Parsed = (Vec<(RawEntry, usize)>, ParsedEntries);

/// Parses a RAR archive (see [`Parsed`]).
pub(super) fn parse(source: &dyn ArchiveByteSource) -> Result<Parsed, ArchiveError> {
    parse_capped(source, MAX_TREE_NODES)
}

fn parse_capped(source: &dyn ArchiveByteSource, max_entries: usize) -> Result<Parsed, ArchiveError> {
    let walked = walk::walk(source, max_entries)?;
    let raw = walked
        .entries
        .iter()
        .enumerate()
        .map(|(index, entry)| (raw_entry(entry), index))
        .collect();
    Ok((raw, ParsedEntries(Arc::new(walked.entries))))
}

fn raw_entry(entry: &Entry) -> RawEntry {
    let is_dir = entry.kind == Kind::Dir;
    RawEntry {
        name: entry.name.clone(),
        is_dir,
        is_symlink: entry.kind == Kind::Symlink,
        // An unknown size lists as zero until the decoder can tell; reading
        // such an entry is refused for now (`read.rs`).
        size: Some(if is_dir { 0 } else { entry.size.unwrap_or(0) }),
        compressed_size: if is_dir { 0 } else { entry.packed_size },
        modified: entry.modified,
        encrypted: entry.encryption.is_some(),
        mode: entry.mode,
        xattrs: Vec::new(),
        sidecar_bytes: None,
    }
}

/// The `rar_headers` fuzz target's body (`crate::fuzzing`): every header the
/// input holds, read the way the walk reads them, then the whole walk.
///
/// The property: a header that parsed also parses from exactly its own bytes,
/// which is what lets the walk's window end right after one. Every refusal is
/// already a typed `ArchiveError`; the fuzzer hunts panics, unbounded
/// allocations, and hangs.
#[cfg(feature = "fuzzing")]
pub(crate) fn fuzz_headers(data: &[u8]) {
    let mut rest = data.strip_prefix(crate::boundary::RAR5_SIGNATURE).unwrap_or(data);
    for _ in 0..256 {
        let Ok(v5::Step::Done(header)) = v5::read_header(rest) else {
            break;
        };
        assert!(
            matches!(v5::read_header(&rest[..header.len]), Ok(v5::Step::Done(_))),
            "a header needs more than its own length"
        );
        let skip = usize::try_from(header.data_size)
            .ok()
            .and_then(|data| header.len.checked_add(data));
        match skip {
            Some(skip) if skip < rest.len() => rest = &rest[skip..],
            _ => break,
        }
    }
    let _ = walk::walk(&super::source::BytesSource::new(data.to_vec()), 10_000);
    let _ = v5::decode_name(data);
}

impl RarStore {
    /// The store over a parse's entries and the tree's path → entry index map.
    pub(super) fn new(entries: ParsedEntries, files: HashMap<String, usize>) -> Self {
        Self {
            entries: entries.0,
            files,
        }
    }

    /// Opens a streaming reader for the file at `inner`. Refuses up front, typed,
    /// what this reader can't serve yet (see `read::plan`), so a caller never
    /// gets a stream that fails for a known reason.
    pub(super) fn open_read(
        &self,
        inner: &str,
        total: u64,
        source: Arc<dyn ArchiveByteSource>,
        runtime: &Runtime,
    ) -> Result<ArchiveEntryReader, ArchiveError> {
        let index = *self
            .files
            .get(inner)
            .ok_or_else(|| ArchiveError::NotFound(inner.to_string()))?;
        let plan = read::plan(&self.entries, index)?;
        let entries = Arc::clone(&self.entries);
        Ok(ArchiveEntryReader::spawn_with(runtime, Some(total), move |tx| {
            if let Err(err) = read::serve(source.as_ref(), &entries, plan, |chunk| tx.send(chunk)) {
                tx.send_err(err);
            }
        }))
    }

    /// The one-pass producer for `wanted` (sanitized path → member), matched to
    /// the entry index the tree kept for each path, run on `runtime`'s blocking
    /// pool. Detached: it ends when the consumer drops.
    pub(super) fn spawn_subtree_extract(
        &self,
        source: Arc<dyn ArchiveByteSource>,
        wanted: HashMap<String, SubtreeMember>,
        tx: SubtreeTx,
        runtime: &Runtime,
    ) {
        let members: Result<Vec<(usize, SubtreeMember)>, ArchiveError> = wanted
            .into_iter()
            .map(|(path, member)| match self.files.get(&path) {
                Some(index) => Ok((*index, member)),
                None => Err(ArchiveError::NotFound(path)),
            })
            .collect();
        let entries = Arc::clone(&self.entries);
        drop(runtime.spawn_blocking(move || match members {
            Ok(members) => read::stream_subtree(source.as_ref(), &entries, members, &tx),
            Err(err) => tx.send_err(err),
        }));
    }
}
