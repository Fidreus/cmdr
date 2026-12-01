//! Linux: mode `0600` passed to `open(2)` with `O_CREAT | O_EXCL`, so the file is owner-only from
//! the call that makes it (the umask can only take bits away). `O_EXCL` also refuses a link at the
//! name, dangling or not, so nothing redirects the create.
//!
//! A POSIX default ACL on the folder still copies its entries onto the file, but the create mode
//! caps them: the group-class bits of `0600` (none) become the file's mask, so every named entry
//! is inert, and `chmod` (owner only) is the one way to widen it (verified on Debian stable,
//! `setfacl -d` + an `O_EXCL` `0600` create, `getfacl` showing `#effective:---`, 2026-12-01).

use std::fs::File;
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// Read and write for the owner, nothing for anyone else.
const OWNER_ONLY: u32 = 0o600;

/// An `O_EXCL` create at mode `0600`.
pub(crate) fn create_new(path: &Path) -> io::Result<File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(OWNER_ONLY)
        .open(path)
}

/// Owner-only by mode. With an ACL the group bits show its mask, so this covers named entries too.
pub(crate) fn is_private_to_current_user(path: &Path) -> io::Result<bool> {
    super::unix::is_owner_only_by_mode(path)
}
