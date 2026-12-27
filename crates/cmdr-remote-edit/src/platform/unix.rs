//! macOS and Linux: mode `0700` from the call that makes the folder.

use std::fs::Permissions;
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::path::Path;

use cmdr_fs::disk;

pub(super) fn private_dir(dir: &Path) -> io::Result<()> {
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => return Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    if !disk::symlink_metadata(dir)?.is_dir() {
        return Err(io::Error::from(io::ErrorKind::NotADirectory));
    }
    // Only the owner may change a mode, so a folder someone else planted in a shared temp dir is
    // refused here rather than trusted.
    disk::set_permissions(dir, Permissions::from_mode(0o700))
}

pub(super) fn make_private(path: &Path) -> io::Result<()> {
    disk::set_permissions(path, Permissions::from_mode(0o600))
}
