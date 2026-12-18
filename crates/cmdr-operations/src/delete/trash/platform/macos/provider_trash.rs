//! The provider-trash route: a no-replace rename into the trash folder macOS names
//! for an item, for a drive whose trash folder syncs (iCloud Drive's
//! `~/Library/Mobile Documents/.Trash`; `routes::DriveTrash::Synced`).
//!
//! It's where `trashItemAtURL` (for an item it allows) and Finder put an iCloud
//! item. `fileproviderd` notices the move and records where it came from
//! (`com.apple.fileprovider.trash-put-back` plus iCloud's parent bookmark), the
//! item stays in iCloud and shows in iCloud.com's Recently Deleted, an online-only
//! one stays online-only (nothing downloads), and it shows in the Trash. A plain
//! rename and a coordinated `moveItem` landed the same way, materialized and
//! dataless alike. Like `trashItemAtURL`'s own result there, it has no Finder Put
//! Back record (`ptbL` in that folder's `.DS_Store`, which only Finder writes);
//! iCloud.com's Recover and Cmdr's History undo restore it.
//!
//! (verified on macOS 27.2.1 (26B131), an ad-hoc-signed probe app launched with
//! `open` on TextEdit-made iCloud Drive files that `trashItemAtURL` refused with
//! 513, then iCloud.com's Recently Deleted, 2026-12-18, cmdr-reports#166.)

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use super::super::routes::provider_trash_name;

/// How many names [`move_to_trash`] tries before giving up (`name 2.ext` … `name 99.ext`).
const MAX_NAME_ATTEMPTS: u32 = 99;

/// The marker `fileproviderd` keeps on a File Provider domain's trash folder (seen
/// on iCloud's `~/Library/Mobile Documents/.Trash`, verified on macOS 27.2.1 with
/// `xattr`, 2026-12-18). Private to Apple, so a folder without it only turns this
/// route off.
const FILE_PROVIDER_TRASH_MARKER: &std::ffi::CStr = c"com.apple.fileprovider.trash";

/// Why the provider's trash didn't take an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ProviderTrashRefusal {
    /// macOS names no trash folder for the drive, or the item has no name.
    NoTrashFolder,
    /// The folder macOS named isn't the provider's own trash (no
    /// [`FILE_PROVIDER_TRASH_MARKER`]): a rename there would move the item out of
    /// the drive, downloading an online-only one inside a call nobody can cancel.
    NotTheProvidersTrash,
    /// The rename's errno.
    Errno(i32),
    /// Every candidate name was taken.
    NamesTaken,
    /// A path holds a NUL byte, which no path the OS produced has.
    Unrepresentable,
}

impl ProviderTrashRefusal {
    /// The refusal's code, for the error-code chain a report reads.
    pub(super) fn code(self) -> String {
        match self {
            Self::NoTrashFolder => "no trash folder".to_string(),
            Self::NotTheProvidersTrash => "not the provider's trash".to_string(),
            Self::Errno(errno) => format!("errno {errno}"),
            Self::NamesTaken => "every name taken".to_string(),
            Self::Unrepresentable => "unrepresentable path".to_string(),
        }
    }
}

/// Moves `path` into the trash folder macOS names for `drive_root`, the root of the
/// drive holding it, never replacing an item already there, and returns where it
/// landed.
///
/// ❗ The DRIVE's trash, ❌ not the item's own `trash_dir_for_path`: with iCloud's
/// "Desktop & Documents Folders" on, an item in `~/Documents` gets
/// `~/Documents/.Trash`, which doesn't exist, while Finder puts it in
/// `~/Library/Mobile Documents/.Trash`, and a rename there lands like any iCloud
/// item's (verified on macOS 27.2.1, a probe app, materialized and online-only,
/// 2026-12-18, cmdr-reports#165).
pub(super) fn move_to_trash(path: &Path, drive_root: &Path) -> Result<Option<PathBuf>, ProviderTrashRefusal> {
    let trash = super::trash_dir_for_path(drive_root).ok_or(ProviderTrashRefusal::NoTrashFolder)?;
    let name = path.file_name().ok_or(ProviderTrashRefusal::NoTrashFolder)?;
    if !is_file_provider_trash(&trash)? {
        return Err(ProviderTrashRefusal::NotTheProvidersTrash);
    }
    let source = CString::new(path.as_os_str().as_bytes()).map_err(|_| ProviderTrashRefusal::Unrepresentable)?;
    for attempt in 1..=MAX_NAME_ATTEMPTS {
        // allowed-std-join: trash runs on the local `root` disk only
        let destination = trash.join(provider_trash_name(name, attempt));
        let c_destination =
            CString::new(destination.as_os_str().as_bytes()).map_err(|_| ProviderTrashRefusal::Unrepresentable)?;
        // SAFETY: both C strings are NUL-terminated and live for the call.
        // `RENAME_EXCL` makes a taken name answer `EEXIST`, ❌ never replace it.
        let result = unsafe { libc::renamex_np(source.as_ptr(), c_destination.as_ptr(), libc::RENAME_EXCL) };
        if result == 0 {
            return Ok(Some(destination));
        }
        let errno = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        if errno != libc::EEXIST {
            return Err(ProviderTrashRefusal::Errno(errno));
        }
    }
    Err(ProviderTrashRefusal::NamesTaken)
}

/// Whether `folder` carries [`FILE_PROVIDER_TRASH_MARKER`], read without following
/// a link.
fn is_file_provider_trash(folder: &Path) -> Result<bool, ProviderTrashRefusal> {
    let c_folder = CString::new(folder.as_os_str().as_bytes()).map_err(|_| ProviderTrashRefusal::Unrepresentable)?;
    // SAFETY: both C strings are NUL-terminated and live for the call; a null buffer
    // with size 0 asks only for the value's length.
    let length = unsafe {
        libc::getxattr(
            c_folder.as_ptr(),
            FILE_PROVIDER_TRASH_MARKER.as_ptr(),
            std::ptr::null_mut(),
            0,
            0,
            libc::XATTR_NOFOLLOW,
        )
    };
    Ok(length >= 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cmdr_fs::testing::TestDir;

    /// The guard that keeps this route from ever moving an item OUT of its drive: a
    /// plain folder (like `~/.Trash`) isn't the provider's trash.
    #[test]
    fn only_a_folder_marked_as_a_file_provider_trash_counts() {
        let dir = TestDir::new("provider_trash_marker");
        assert_eq!(is_file_provider_trash(&dir), Ok(false));
        let marked = std::process::Command::new("xattr")
            .args(["-w", "com.apple.fileprovider.trash", ""])
            .arg(&*dir)
            .status();
        assert!(marked.is_ok_and(|status| status.success()), "xattr -w");
        assert_eq!(is_file_provider_trash(&dir), Ok(true));
    }
}
