//! The host's own "Change attributes" read and write, by OS path: what `cmdr-local`'s volumes
//! answer `Volume::read_attributes` and `Volume::write_attributes` with, on the blocking pool.
//!
//! Every read is an `lstat` and every write lands on the item itself, ❌ never through a link:
//! - macOS: `fchmodat(…, AT_SYMLINK_NOFOLLOW)` for the mode, `lchflags` for the flags (a
//!   read-modify-write of the four user flags, every other `st_flags` bit kept).
//! - Linux: the mode through an `O_PATH | O_NOFOLLOW` descriptor, `chmod`ed at
//!   `/proc/self/fd/<n>`, the way glibc 2.32+ implements `fchmodat(…, AT_SYMLINK_NOFOLLOW)`
//!   itself. ❌ Not that call: our glibc floor is 2.31, where it answers `ENOTSUP` for every
//!   path. The descriptor's own `fstat` names the item, so the link check, the identity
//!   check, and the write all hit one inode. No `/proc` answers `NotSupported`, ❌ never a
//!   fallback to `chmod(path)`, which follows a link.
//! - Windows: the four DOS attributes in one `SetFileAttributesW`, the rest of the word kept.
//!
//! The step order inside one write is `attribute_steps.rs`'s; each OS's body is its arm in
//! `platform/` (`read_attributes`, `write_attributes`), over the guards here.

use std::fs::Metadata;
use std::io;
use std::path::Path;

use super::attribute_steps::{self, AttributeSyscalls};
use super::{AttributeModel, AttributeRefusal, AttributeState, AttributeWriteError};
use crate::volume::{EntryKind, VolumeError};

/// What the item at `path` itself wears (an `lstat`: a link answers as the link).
pub fn read_local_attributes(path: &Path) -> io::Result<AttributeState> {
    super::platform::read_attributes(path)
}

/// Lands `target` (mode, flags, and DOS attributes; the rest of it is ignored) on the item at
/// `path`, and answers what it reads afterwards. Refuses, untouched, a link, an item whose
/// identity isn't `target`'s (when both have one), and a class this OS can't write.
pub fn write_local_attributes(path: &Path, target: &AttributeState) -> Result<AttributeState, AttributeWriteError> {
    super::platform::write_attributes(path, target)
}

pub(crate) fn kind_of(meta: &Metadata) -> EntryKind {
    let file_type = meta.file_type();
    if file_type.is_symlink() {
        EntryKind::Symlink
    } else if file_type.is_dir() {
        EntryKind::Directory
    } else {
        EntryKind::File
    }
}

/// The guards every write runs ([`AttributeState::refusal_before_writing`] against what this OS
/// writes, `writable`), then the steps.
pub(crate) fn write_through(
    path: &Path,
    current: &AttributeState,
    target: &AttributeState,
    writable: &AttributeModel,
    sys: &mut impl AttributeSyscalls,
) -> Result<AttributeState, AttributeWriteError> {
    if let Some(refusal) = current.refusal_before_writing(target, writable) {
        return Err(AttributeWriteError::untouched(refusal));
    }
    attribute_steps::land(sys, current, target).map_err(|refused| AttributeWriteError {
        refusal: AttributeRefusal::Volume(volume_error(&refused.cause, path)),
        resulted: refused.resulted.map(Box::new),
    })
}

fn volume_error(e: &io::Error, path: &Path) -> VolumeError {
    if e.kind() == io::ErrorKind::Unsupported {
        VolumeError::NotSupported
    } else {
        VolumeError::from_io_at(e, path)
    }
}

pub(crate) fn refused_read(e: &io::Error, path: &Path) -> AttributeWriteError {
    AttributeWriteError::untouched(AttributeRefusal::Volume(VolumeError::from_io_at(e, path)))
}

pub(crate) fn unsupported() -> io::Error {
    io::Error::from(io::ErrorKind::Unsupported)
}
