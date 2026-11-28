//! RAR reading (read-only, forever): our own sans-IO container parser over the
//! shared byte-source seam, the shared tree builder on top, and per-entry reads.
//! `CLAUDE.md` holds the must-knows, `DETAILS.md` the format notes, what reads
//! today, and the fixtures.
//!
//! - `vint.rs` + `v5.rs`: RAR 5 headers, `v4.rs`: RAR 4 blocks, both from byte
//!   slices; no I/O.
//! - `walk.rs`: the header walk through an [`ArchiveByteSource`], with its
//!   read-ahead, producing version-neutral `entry.rs` entries.
//! - `read.rs`: what a read of an entry can serve, the stored-data reader, and
//!   the one-pass subtree producer. `checksum.rs`: CRC32 and BLAKE2sp.

use std::collections::HashMap;
use std::sync::Arc;

use cmdr_fs::rt::Runtime;
use jiff::tz::TimeZone;
use zeroize::Zeroizing;

use super::error::ArchiveError;
use super::extract::{SubtreeMember, SubtreeTx};
use super::raw::{MAX_TREE_NODES, RawEntry};
use super::reader::ArchiveEntryReader;
use super::source::ArchiveByteSource;

mod checksum;
mod crypto;
mod decode;
mod entry;
mod read;
mod v4;
mod v5;
mod vint;
mod walk;

#[cfg(test)]
mod decode_test;
#[cfg(test)]
mod encrypted_test;
#[cfg(test)]
mod fixture_patches;
#[cfg(test)]
mod golden;
#[cfg(test)]
mod golden_test;
#[cfg(test)]
mod hostile_test;
#[cfg(test)]
mod hostile_v4_test;
#[cfg(test)]
mod oracle_expectations;
#[cfg(test)]
mod oracle_test;
#[cfg(test)]
mod solid_test;
#[cfg(test)]
pub(crate) mod test_builder;
#[cfg(test)]
mod throughput_test;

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

/// Parses a RAR archive (see [`Parsed`]), reading RAR 4's DOS times (the
/// writer's wall clock) in the machine's zone. `password` opens a
/// header-encrypted archive (`Encrypted` without one, `WrongPassword` for a
/// wrong one); any other archive ignores it.
pub(super) fn parse(source: &dyn ArchiveByteSource, password: Option<&str>) -> Result<Parsed, ArchiveError> {
    parse_in(source, &TimeZone::system(), password)
}

/// [`parse`] with the zone that stands for "local" spelled out, so a test
/// doesn't depend on the machine's.
pub(super) fn parse_in(
    source: &dyn ArchiveByteSource,
    zone: &TimeZone,
    password: Option<&str>,
) -> Result<Parsed, ArchiveError> {
    parse_capped(source, MAX_TREE_NODES, zone, password)
}

fn parse_capped(
    source: &dyn ArchiveByteSource,
    max_entries: usize,
    zone: &TimeZone,
    password: Option<&str>,
) -> Result<Parsed, ArchiveError> {
    let walked = walk::walk(source, max_entries, zone, password)?;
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
/// input holds, read the way the walk reads them (as RAR 4 blocks after a RAR 4
/// signature, else as RAR 5 headers), then the whole walk.
///
/// The property: a header that parsed also parses from exactly its own bytes,
/// which is what lets the walk's window end right after one. Every refusal is
/// already a typed `ArchiveError`; the fuzzer hunts panics, unbounded
/// allocations, and hangs.
#[cfg(feature = "fuzzing")]
pub(crate) fn fuzz_headers(data: &[u8]) {
    use vint::Step;

    /// Walks `rest` header by header with `parse`, which answers a header's
    /// length and data size.
    fn each_header(mut rest: &[u8], parse: impl Fn(&[u8]) -> Option<(usize, u64)>) {
        for _ in 0..256 {
            let Some((len, data_size)) = parse(rest) else {
                break;
            };
            assert!(parse(&rest[..len]).is_some(), "a header needs more than its own length");
            let skip = usize::try_from(data_size).ok().and_then(|data| len.checked_add(data));
            match skip {
                Some(skip) if skip < rest.len() => rest = &rest[skip..],
                _ => break,
            }
        }
    }

    if let Some(rest) = data.strip_prefix(crate::boundary::RAR4_SIGNATURE) {
        each_header(rest, |buf| match v4::read_block(buf) {
            Ok(Step::Done(block)) => Some((block.len, block.data_size)),
            _ => None,
        });
        let _ = v4::decode_name(rest, true);
    } else {
        let rest = data.strip_prefix(crate::boundary::RAR5_SIGNATURE).unwrap_or(data);
        each_header(rest, |buf| match v5::read_header(buf) {
            Ok(Step::Done(header)) => Some((header.len, header.data_size)),
            _ => None,
        });
        let _ = v5::decode_name(data);
    }
    let _ = walk::walk(
        &super::source::BytesSource::new(data.to_vec()),
        10_000,
        &TimeZone::UTC,
        None,
    );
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
    /// what this reader can't serve (see `read::plan`), so a caller never gets a
    /// stream that fails for a known reason: an encrypted entry with no
    /// `password` is `Encrypted` here. The key derivation runs in the producer,
    /// so a wrong password arrives on the stream (`WrongPassword`), as zip's and
    /// 7z's do.
    pub(super) fn open_read(
        &self,
        inner: &str,
        total: u64,
        source: Arc<dyn ArchiveByteSource>,
        password: Option<&str>,
        runtime: &Runtime,
    ) -> Result<ArchiveEntryReader, ArchiveError> {
        let index = *self
            .files
            .get(inner)
            .ok_or_else(|| ArchiveError::NotFound(inner.to_string()))?;
        let plan = read::plan(&self.entries, index, password.is_some())?;
        let entries = Arc::clone(&self.entries);
        let password = password.map(|password| Zeroizing::new(password.to_string()));
        Ok(ArchiveEntryReader::spawn_with(runtime, Some(total), move |tx| {
            let password = password.as_deref().map(String::as_str);
            if let Err(err) = read::serve(source.as_ref(), &entries, &plan, password, &tx) {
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
        password: Option<&str>,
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
        let password = password.map(|password| Zeroizing::new(password.to_string()));
        drop(runtime.spawn_blocking(move || match members {
            Ok(members) => {
                let password = password.as_deref().map(String::as_str);
                read::stream_subtree(source.as_ref(), &entries, members, password, &tx);
            }
            Err(err) => tx.send_err(err),
        }));
    }
}
