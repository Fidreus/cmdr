//! What both Unixes check first: a regular file this user owns, with no group or other bits.
//! Each OS's create lives beside it (`macos.rs`, `linux.rs`), since only macOS has to keep a
//! folder's ACL off the file in the same call.

use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// A regular file (not a link) this user owns, with no group or other bits.
pub(crate) fn is_owner_only_by_mode(path: &Path) -> io::Result<bool> {
    let meta = std::fs::symlink_metadata(path)?;
    // SAFETY: `geteuid` takes no arguments, shares no memory, and can't fail.
    let me = unsafe { libc::geteuid() };
    Ok(meta.is_file() && meta.uid() == me && meta.mode() & 0o077 == 0)
}
