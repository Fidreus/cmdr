//! APFS's `clonefile(2)`.

use std::ffi::CString;
use std::fs::{File, OpenOptions, Permissions};
use std::io;
use std::os::macos::fs::MetadataExt as _;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use crate::metadata::LandedMetadata;

/// `<sys/clonefile.h>`: don't follow a link at the source.
const CLONE_NOFOLLOW: u32 = 0x0001;
/// `<sys/clonefile.h>`: the clone belongs to the caller, not the source's owner.
const CLONE_NOOWNERCOPY: u32 = 0x0002;

pub(in crate::clone_file) fn clone_writable(original: &Path, clone: &Path) -> io::Result<Option<File>> {
    let flagged = std::fs::symlink_metadata(original)?.st_flags() != 0;
    if flagged || LandedMetadata::of_source_acl(original).has_acl() {
        return Ok(None);
    }
    let to_c = |path: &Path| {
        CString::new(path.as_os_str().as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
    };
    let (from, to) = (to_c(original)?, to_c(clone)?);
    // SAFETY: both pointers are NUL-terminated strings that outlive the call.
    if unsafe { libc::clonefile(from.as_ptr(), to.as_ptr(), CLONE_NOFOLLOW | CLONE_NOOWNERCOPY) } != 0 {
        let err = io::Error::last_os_error();
        return match err.raw_os_error() {
            // Not a cloning filesystem, or the two paths are on different volumes.
            Some(libc::ENOTSUP | libc::EXDEV) => Ok(None),
            _ => Err(err),
        };
    }
    // The clone wears the original's mode, maybe read-only; the caller puts
    // the original's back once it's done writing.
    std::fs::set_permissions(clone, Permissions::from_mode(0o600))?;
    OpenOptions::new().read(true).write(true).open(clone).map(Some)
}
