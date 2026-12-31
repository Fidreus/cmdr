//! Which node of a local disk an entry is ([`NodeId`]), for whatever has to tell one entry from
//! another at the same name: the ledgers (`ledger.rs`) and the stamps (`removal/stamp.rs`).

use std::fs::Metadata;
use std::path::Path;

use cmdr_fs::file_identity::{FileId, Follow};

/// A local filesystem node. Equal ids are the same file: the device disambiguates
/// node numbers, which are only unique per filesystem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NodeId(FileId);

impl NodeId {
    /// The node id of the entry at `path`, which the caller already stat'd with
    /// `symlink_metadata`: off `meta` where the OS's metadata carries one (POSIX's
    /// `st_dev`/`st_ino`, no extra call), else read through a handle at `path`, the
    /// link itself (Windows' volume serial and file id, `FileId::at`). `None` where
    /// neither answers.
    pub(crate) fn of_stat(path: &Path, meta: &Metadata) -> Option<Self> {
        FileId::of(meta)
            .or_else(|| FileId::at(path, Follow::NotLinks))
            .map(Self)
    }
}
