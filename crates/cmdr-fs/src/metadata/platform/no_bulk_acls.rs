//! The bulk ACL read's answers on an OS where no ACL makes a removal lock (every one
//! but macOS): nothing to read in bulk, and an item's lock is its plain
//! `removal_lock_of`.

use std::ffi::OsString;
use std::fs::Metadata;
use std::path::Path;

use super::super::RemovalLock;

/// No ACL makes a lock here, so nothing reads one in bulk.
pub(crate) fn folder_acls(
    _folder: &Path,
    _max_entries: usize,
    _stop: &dyn Fn() -> bool,
) -> Option<std::collections::HashMap<OsString, bool>> {
    None
}

/// The item's own `removal_lock_of`: no ACL makes a lock here.
pub(crate) fn removal_lock_given_acl(path: &Path, lstat: &Metadata, _wears_acl: bool) -> RemovalLock {
    super::imp::removal_lock_of(path, lstat)
}
