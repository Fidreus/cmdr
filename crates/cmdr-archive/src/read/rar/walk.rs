//! The header walk: the one piece of the RAR parser that does I/O. It reads
//! through an [`ArchiveByteSource`] (local, or any parent volume's ranged read),
//! hands byte slices to the sans-IO header parser (`v5.rs` or `v4.rs`, picked by
//! signature), and skips each data area by its packed size, producing the
//! version-neutral [`Entry`] list.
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
//! them.

use std::collections::HashMap;

use jiff::tz::TimeZone;

use super::super::error::ArchiveError;
use super::super::name::{SanitizedName, sanitize_entry_name};
use super::super::source::ArchiveByteSource;
use super::super::zip_times::wall_clock_to_unix;
use super::checksum::Expected;
use super::entry::{Encryption, Entry, Kind, Method};
use super::v4;
use super::v5::{self, FileHeader, HFL_SPLIT_AFTER, HFL_SPLIT_BEFORE, HostOs, RedirectionKind};
use super::vint::{Step, corrupt};
use crate::boundary::{RAR4_SIGNATURE, RAR5_SIGNATURE};

/// The first window's size.
const FIRST_WINDOW: usize = 64 * 1024;
/// The window never shrinks below this (a few typical headers).
pub(super) const MIN_WINDOW: usize = 4 * 1024;
/// Nor grows past this.
pub(super) const MAX_WINDOW: usize = 1024 * 1024;

/// What a walk found.
pub(super) struct Walked {
    pub entries: Vec<Entry>,
}

/// Walks every header of the archive in `source`, keeping at most
/// `max_entries` file entries (`TooLarge` past it). `zone` is the one RAR 4's
/// DOS times (the writer's wall clock) are read in.
pub(super) fn walk(
    source: &dyn ArchiveByteSource,
    max_entries: usize,
    zone: &TimeZone,
) -> Result<Walked, ArchiveError> {
    let mut window = ReadAhead::new(source);
    let signature = window.at(0, RAR5_SIGNATURE.len())?;
    if signature.starts_with(RAR5_SIGNATURE) {
        walk_v5(&mut window, Collector::new(max_entries))
    } else if signature.starts_with(RAR4_SIGNATURE) {
        walk_v4(&mut window, Collector::new(max_entries), zone)
    } else {
        Err(ArchiveError::NotAnArchive)
    }
}

fn walk_v5(window: &mut ReadAhead<'_>, mut found: Collector) -> Result<Walked, ArchiveError> {
    let size = window.size;
    let mut pos = v5::SIGNATURE_LEN;
    let mut seen_main = false;

    // A walk that reaches the end of the file without an end header still
    // lists what it read: RAR stops at the end header, but a truncated tail
    // only hurts the entries whose data it cut (they fail at read time).
    while pos < size {
        let header = read_header_at(window, pos, v5::HEADER_PREFIX_LEN, v5::read_header)?;
        let data_start = pos + header.len as u64;
        let next = data_start
            .checked_add(header.data_size)
            .ok_or_else(|| corrupt("a data size past the end of any file"))?;

        if !seen_main {
            // RAR puts the main header right after the signature (after the
            // encryption header, which this reader can't decrypt yet).
            match header.body {
                v5::Body::Main(ref main) => {
                    if main.volume && main.volume_number.is_some_and(|n| n > 0) {
                        return Err(later_volume());
                    }
                    seen_main = true;
                }
                v5::Body::Encryption => return Err(header_encryption()),
                _ => return Err(corrupt("no main header after the signature")),
            }
            pos = next;
            continue;
        }

        match header.body {
            v5::Body::Main(_) => return Err(corrupt("a second main header")),
            v5::Body::Encryption => return Err(corrupt("an encryption header after the main header")),
            v5::Body::End => break,
            v5::Body::Service | v5::Body::Unknown => {}
            v5::Body::File(file) => {
                // The first volume's files can't continue from an earlier one.
                if header.flags & HFL_SPLIT_BEFORE != 0 {
                    return Err(corrupt("a file continuing from a previous volume in the first one"));
                }
                let entry = v5_entry(
                    *file,
                    data_start,
                    header.data_size,
                    header.flags & HFL_SPLIT_AFTER != 0,
                    &mut found,
                );
                found.push(entry)?;
            }
        }
        // Every header is at least seven bytes, so the walk always advances.
        pos = next;
    }
    if !seen_main {
        return Err(corrupt("no main header after the signature"));
    }
    Ok(found.done())
}

fn walk_v4(window: &mut ReadAhead<'_>, mut found: Collector, zone: &TimeZone) -> Result<Walked, ArchiveError> {
    let size = window.size;
    let mut pos = v4::SIGNATURE_LEN;
    // `None` until the main header, which must come first; then whether this
    // part says it's a set's first (a later part has no files of its own to
    // start the listing with).
    let mut later_part: Option<bool> = None;

    // As in RAR 5, a missing end block (libarchive's `rar_noeof`) still lists.
    while pos < size {
        let block = read_header_at(window, pos, v4::BLOCK_PREFIX_LEN, v4::read_block)?;
        let data_start = pos + block.len as u64;
        let next = data_start
            .checked_add(block.data_size)
            .ok_or_else(|| corrupt("a data size past the end of any file"))?;

        let Some(later) = later_part else {
            let v4::Body::Main(main) = block.body else {
                return Err(corrupt("no main header after the signature"));
            };
            if main.encrypted_headers {
                return Err(header_encryption());
            }
            // RAR 3.0 and later mark a set's first part; an older writer marks
            // none, so only a split file below can tell a later part.
            later_part = Some(main.volume && !main.first_volume);
            pos = next;
            continue;
        };

        match block.body {
            v4::Body::Main(_) => return Err(corrupt("a second main header")),
            v4::Body::End => break,
            v4::Body::Service | v4::Body::Skipped => {}
            v4::Body::File(file) => {
                if file.split_before {
                    return Err(if later {
                        later_volume()
                    } else {
                        corrupt("a file continuing from a previous volume in the first one")
                    });
                }
                let entry = v4_entry(*file, data_start, block.data_size, zone, &mut found);
                found.push(entry)?;
            }
        }
        // `HEAD_SIZE` is at least seven bytes, so the walk always advances.
        pos = next;
    }
    if later_part.is_none() {
        return Err(corrupt("no main header after the signature"));
    }
    Ok(found.done())
}

fn later_volume() -> ArchiveError {
    ArchiveError::Unsupported("a later RAR volume opened on its own".to_string())
}

/// Until header decryption lands: `Unsupported`, ❌ never `Encrypted`, which
/// would open a password prompt whose answer loops straight back to it.
fn header_encryption() -> ArchiveError {
    ArchiveError::Unsupported("RAR header encryption".to_string())
}

/// Parses the header at `pos` with `parse`, fetching what it asks for, from
/// `prefix` bytes on.
fn read_header_at<T>(
    window: &mut ReadAhead<'_>,
    pos: u64,
    prefix: usize,
    parse: impl Fn(&[u8]) -> Result<Step<T>, ArchiveError>,
) -> Result<T, ArchiveError> {
    let mut need = prefix;
    loop {
        let size = window.size;
        let available = window.at(pos, need)?;
        // A source that ends before the size it reported (a file truncated
        // under us) can't serve more on a retry either.
        if (available.len() as u64) < (need as u64).min(size - pos) {
            return Err(corrupt("the file ended before its reported size"));
        }
        match parse(available)? {
            Step::Done(header) => {
                window.served_header();
                return Ok(header);
            }
            // Past the end of the file, asking again can't bring more bytes:
            // the header is cut off.
            Step::Need(more) if pos.saturating_add(more as u64) > size => {
                return Err(corrupt("a header running past the end of the file"));
            }
            Step::Need(more) => need = more,
        }
    }
}

/// The entries a walk keeps, with what later entries are judged against: the
/// latest entry under each sanitized name (for hard links) and whether a solid
/// group has started.
struct Collector {
    entries: Vec<Entry>,
    /// The latest entry under each sanitized name, so a hard link resolves to
    /// what its target name meant at that point in the archive.
    by_name: HashMap<String, usize>,
    /// Whether an earlier entry with data opened a solid group.
    group_started: bool,
    max_entries: usize,
}

impl Collector {
    fn new(max_entries: usize) -> Self {
        Self {
            entries: Vec::new(),
            by_name: HashMap::new(),
            group_started: false,
            max_entries,
        }
    }

    /// Whether an entry of `kind` with the solid bit is an orphan: a solid
    /// member continues the dictionary of the group an earlier entry with data
    /// opened, and one with nothing before it has no group to continue. Entries
    /// with no data (directories, links) neither open nor break a run.
    fn solid_orphan(&mut self, kind: Kind, solid: bool) -> bool {
        let carries_data = kind == Kind::File;
        let orphan = carries_data && solid && !self.group_started;
        if carries_data {
            self.group_started = true;
        }
        orphan
    }

    fn push(&mut self, entry: Entry) -> Result<(), ArchiveError> {
        if let SanitizedName::Accepted(path) = sanitize_entry_name(&entry.name) {
            self.by_name.insert(path, self.entries.len());
        }
        self.entries.push(entry);
        if self.entries.len() > self.max_entries {
            return Err(ArchiveError::TooLarge(format!(
                "RAR exceeds the {}-entry limit",
                self.max_entries
            )));
        }
        Ok(())
    }

    /// A hard link's or file copy's target: the latest EARLIER entry under the
    /// sanitized target name, and only when that's a regular file (not a
    /// directory, not itself a link, so links never chain or cycle). `None`
    /// reads as `Corrupt`.
    fn resolve_link(&self, target: &[u8]) -> Option<usize> {
        let SanitizedName::Accepted(path) = sanitize_entry_name(&v5::decode_name(target)) else {
            return None;
        };
        let index = *self.by_name.get(&path)?;
        (self.entries.get(index)?.kind == Kind::File).then_some(index)
    }

    fn done(self) -> Walked {
        Walked { entries: self.entries }
    }
}

/// Turns a RAR 5 file header into a version-neutral entry.
fn v5_entry(file: FileHeader, data_start: u64, data_size: u64, split_after: bool, found: &mut Collector) -> Entry {
    let kind = match &file.redirection {
        Some(link) if link.kind == RedirectionKind::Symlink => Kind::Symlink,
        Some(link) => Kind::HardLink(found.resolve_link(&link.target)),
        None if file.is_dir => Kind::Dir,
        None => Kind::File,
    };
    // Only a Unix host records POSIX permission bits; setuid, setgid, and
    // sticky never travel out of an untrusted archive.
    let mode = match file.host_os {
        HostOs::Unix => Some((file.attributes & 0o777) as u32).filter(|bits| *bits != 0),
        HostOs::Windows | HostOs::Other(_) => None,
    };
    Entry {
        name: v5::decode_name(&file.name),
        kind,
        size: file.unpacked_size,
        packed_offset: data_start,
        packed_size: data_size,
        method: if file.compression.method() == 0 {
            Method::Stored
        } else {
            Method::Rar5(file.compression.info)
        },
        solid: file.compression.solid(),
        solid_orphan: found.solid_orphan(kind, file.compression.solid()),
        encryption: file.encryption.map(Encryption::Rar5),
        split_after,
        checksums: file.checksums,
        modified: file.mtime,
        mode,
    }
}

/// Turns a RAR 4 file header into a version-neutral entry, reading its DOS time
/// as a wall clock in `zone`.
fn v4_entry(file: v4::FileHeader, data_start: u64, data_size: u64, zone: &TimeZone, found: &mut Collector) -> Entry {
    let kind = match file.kind {
        v4::FileKind::File => Kind::File,
        v4::FileKind::Dir => Kind::Dir,
        v4::FileKind::Symlink => Kind::Symlink,
    };
    Entry {
        name: file.name,
        kind,
        size: Some(file.unpacked_size),
        packed_offset: data_start,
        packed_size: data_size,
        method: if file.stored {
            Method::Stored
        } else {
            Method::Rar4 { unp_ver: file.unp_ver }
        },
        solid: file.solid,
        solid_orphan: found.solid_orphan(kind, file.solid),
        encryption: file.encryption,
        split_after: file.split_after,
        checksums: Expected {
            crc32: Some(file.crc32),
            blake2sp: None,
        },
        modified: file.mtime.and_then(|wall| wall_clock_to_unix(wall, zone)),
        mode: file.mode,
    }
}

/// The forward read-ahead window over the source.
struct ReadAhead<'a> {
    source: &'a dyn ArchiveByteSource,
    size: u64,
    start: u64,
    buf: Vec<u8>,
    next_len: usize,
    /// Headers parsed out of the current window.
    served: usize,
}

impl<'a> ReadAhead<'a> {
    fn new(source: &'a dyn ArchiveByteSource) -> Self {
        Self {
            source,
            size: source.size(),
            start: 0,
            buf: Vec::new(),
            next_len: FIRST_WINDOW,
            served: 0,
        }
    }

    fn served_header(&mut self) {
        self.served += 1;
    }

    /// The bytes from `pos` on: at least `need` of them, or everything up to
    /// the end of the file when fewer remain.
    fn at(&mut self, pos: u64, need: usize) -> Result<&[u8], ArchiveError> {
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
