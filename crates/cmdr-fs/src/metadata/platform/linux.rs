//! Linux: POSIX ACLs through `exacl`, no user flags (`chattr`'s need `CAP_LINUX_IMMUTABLE`,
//! and Hidden is a dot-name), no settable birth date, and nothing that blocks a removal the
//! way macOS's Locked does.

use std::ffi::OsString;
use std::fs::{File, Metadata};
use std::path::Path;

use super::super::{ClassOutcome, MetadataCaps, MetadataClasses, RemovalLock, StagedItem, Unblock, UserFlags, Xattr};
use crate::log_private::LogPrivate;

pub use super::unix::Acl;
pub(crate) use super::unix::{
    local_xattr_names, mode_of, open_parent_folder, probe_umask, write_mode_at, write_mode_staged, write_xattrs,
    xattrs_at,
};

/// Only `user.*`: `system.posix_acl_*` is the ACL (`exacl` carries it), and `trusted.*` and
/// `security.*` need privileges a desktop app doesn't have.
pub(crate) fn carries_xattr(name: &OsString) -> bool {
    name.as_encoded_bytes().starts_with(b"user.")
}

/// Every carried xattr, each read whole.
pub(crate) fn local_xattrs(file: &File) -> Vec<Xattr> {
    super::unix::local_xattrs_with(file, |_| None).0
}

/// No resource forks here: every xattr is read whole.
pub(crate) fn local_xattrs_leaving_large_fork(file: &File) -> (Vec<Xattr>, Option<u64>) {
    (local_xattrs(file), None)
}

/// Never reached: no source here leaves a fork behind.
pub(crate) fn stream_fork(_source: &File, _len: u64, _item: StagedItem<'_>) -> ClassOutcome {
    ClassOutcome::NotApplicable
}

pub(crate) fn flags_of(_meta: &Metadata) -> UserFlags {
    UserFlags::NONE
}

pub(crate) fn add_flags(_path: &Path, _flags: UserFlags) -> ClassOutcome {
    ClassOutcome::NotApplicable
}

/// A named user or group, or a default ACL, is what makes it more than the mode.
pub(crate) fn read_acl(path: &Path) -> Option<Acl> {
    match exacl::getfacl(path, None) {
        Ok(entries)
            if entries
                .iter()
                .any(|e| !e.name.is_empty() || e.flags.contains(exacl::Flag::DEFAULT)) =>
        {
            Some(Acl(entries))
        }
        Ok(_) => None,
        Err(e) => {
            log::debug!(target: "metadata", "couldn't read the ACL of {}: {e}", LogPrivate::path(path));
            None
        }
    }
}

pub(crate) fn write_acl(path: &Path, acl: &Acl) -> ClassOutcome {
    match exacl::setfacl(&[path], &acl.0, None) {
        Ok(()) => ClassOutcome::Kept,
        Err(e) => {
            log::debug!(target: "metadata", "couldn't set the ACL on {}: {e}", LogPrivate::path(path));
            ClassOutcome::Refused
        }
    }
}

pub(crate) fn clear_blockers(_path: &Path) -> Unblock {
    Unblock::NothingToClear
}

pub(crate) fn removal_lock(_path: &Path) -> RemovalLock {
    RemovalLock::Free
}

pub(crate) fn removal_lock_of(_path: &Path, _lstat: &Metadata) -> RemovalLock {
    RemovalLock::Free
}

pub(crate) use super::no_bulk_acls::{folder_acls, removal_lock_given_acl};

/// Linux can't set a creation date (`statx` reads it) and has no user flags.
pub const LOCAL_DISK_CAPS: MetadataCaps = MetadataCaps {
    stores: MetadataClasses::MODE.union(MetadataClasses::XATTRS),
    reports: MetadataClasses::CREATED
        .union(MetadataClasses::MODE)
        .union(MetadataClasses::XATTRS),
    folder_stores: MetadataClasses::MODE.union(MetadataClasses::XATTRS),
    folder_dates: true,
    staged_flags: UserFlags::NONE,
};

/// No settable birth date on Linux, and dates through `std` (`futimens`); a link's own dates
/// would need `utimensat(AT_SYMLINK_NOFOLLOW)`.
pub(crate) use super::std_dates::{CREATED_SETTABLE, is_unsupported, set_dates};
