//! The version-neutral RAR entry the walk produces and every read consumes.
//! RAR 5 and RAR 4 headers both land here, so the store, the readers, and the
//! one-pass producer never ask which version wrote an entry.

use super::checksum::Expected;
use super::v5::FileEncryption;

/// One file header, as the readers need it.
#[derive(Debug, Clone)]
pub(super) struct Entry {
    /// The decoded stored name, before `sanitize_entry_name` (which `build_index`
    /// applies, like every format's).
    pub name: String,
    pub kind: Kind,
    /// The unpacked size, `None` when the header says it's unknown.
    pub size: Option<u64>,
    /// Where the entry's packed data starts in the archive file.
    pub packed_offset: u64,
    /// The packed data's length in this volume.
    pub packed_size: u64,
    pub method: Method,
    /// Solid, with no earlier entry to continue: `Corrupt` on read.
    pub solid_orphan: bool,
    pub encryption: Option<Encryption>,
    /// The data continues in the next volume.
    pub split_after: bool,
    pub checksums: Expected,
    pub modified: Option<i64>,
    pub mode: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    File,
    Dir,
    /// A Unix or Windows symlink or a junction: lists as a link, extracts to
    /// nothing, and its data (if any) never reaches a reader.
    Symlink,
    /// A hard link or file copy: lists as a file and reads the target's bytes.
    /// The target is an EARLIER regular file's entry index, resolved once at
    /// parse; `None` (a later entry, a link, a directory, itself, or a name the
    /// sanitizer refused) reads as `Corrupt`.
    HardLink(Option<usize>),
}

/// How an entry's data is encrypted, kept whole for the decryption to come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Encryption {
    /// RAR 5's file encryption record (AES-256).
    Rar5(FileEncryption),
    /// RAR 4's file flag 0x04, with the 8-byte salt RAR 2.9 and later record
    /// (file flag 0x400). The cipher depends on the entry's `UNP_VER`.
    Rar4 { salt: Option<[u8; 8]> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Method {
    /// Method 0: the packed bytes are the file.
    Stored,
    Compressed,
}
