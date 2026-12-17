//! "Change attributes" on a local path, for both siblings: what it offers (the filesystem's
//! RAW type string plus the mount's read-only flag, classified by one pure table,
//! [`model_for`]; each sibling probes its own OS in `platform/`), and the three `Volume` doors
//! on the blocking pool over `cmdr_fs::metadata`'s host read and write.
//!
//! ❗ The raw string, ❌ never `cmdr_fs::filesystem_kind::FilesystemKind`: that enum folds
//! tmpfs, nfs, overlay, and f2fs into `Other`, and the Linux E2E container runs on `overlay`.

use cmdr_fs::metadata::{
    AttributeModel, AttributeModelAnswer, AttributeRefusal, AttributeState, AttributeWriteError, AttributesUnavailable,
    DosAttributes, UserFlags,
};

/// The OS whose rules a classification follows: a parameter, so every OS's test run pins
/// every OS's table. Each sibling's probe names its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code, reason = "a build names its own OS's variant; the tests name all three")]
pub(crate) enum HostOs {
    MacOs,
    Linux,
    Windows,
}

/// Filesystems whose modes are real POSIX modes a `chmod` changes.
const POSIX_TYPES: &[&str] = &[
    "apfs", "hfs", "ext2", "ext3", "ext4", "btrfs", "xfs", "zfs", "nfs", "nfs4", "tmpfs", "overlay", "f2fs",
];

/// Filesystems whose driver fakes one mode for every item (from the mount options).
const NO_PERMISSION_TYPES: &[&str] = &["msdos", "vfat", "fat", "fat32", "exfat"];

/// macOS's FAT and exFAT drivers: no real mode, but `chflags hidden` lands as the on-disk DOS
/// hidden attribute on files and folders alike. Locked (`uchg`) lands on a file only: a
/// folder drops it without an error, so it isn't offered (verified on macOS 27.2.1,
/// `fat_attributes_hand_run` on real images, 2026-12-17).
const MACOS_DOS_FLAG_TYPES: &[&str] = &["msdos", "exfat"];

/// Shares the OS mounted (macOS `smbfs`, Linux `cifs`): Cmdr's direct connection offers what
/// the server keeps, the mount fakes it.
const OS_MOUNTED_SHARES: &[&str] = &["smbfs", "cifs", "smb3"];

/// Windows filesystems that keep the four DOS attributes.
const DOS_TYPES: &[&str] = &["ntfs", "refs", "fat", "fat32", "exfat"];

/// What a person can change on a path of filesystem `raw_type` (`None`: the probe couldn't
/// tell) on `os`, mounted read-only or not. Read-only wins over everything but the two
/// answers that name a better way (connect to the share directly; a filesystem with no
/// permissions offers nothing even writable).
pub(crate) fn model_for(raw_type: Option<&str>, read_only: bool, os: HostOs) -> AttributeModelAnswer {
    use AttributeModelAnswer::{Available, Unavailable};
    let Some(raw_type) = raw_type.map(str::to_ascii_lowercase) else {
        return Unavailable(AttributesUnavailable::UnknownFilesystem);
    };
    let is = |types: &[&str]| types.contains(&raw_type.as_str());
    if os == HostOs::Windows {
        return if !is(DOS_TYPES) {
            Unavailable(AttributesUnavailable::UnknownFilesystem)
        } else if read_only {
            Unavailable(AttributesUnavailable::ReadOnlyVolume)
        } else {
            Available(AttributeModel::DOS)
        };
    }
    if is(OS_MOUNTED_SHARES) {
        return Unavailable(AttributesUnavailable::ThroughOsMount);
    }
    let dos_flags_on_macos = os == HostOs::MacOs && is(MACOS_DOS_FLAG_TYPES);
    if is(NO_PERMISSION_TYPES) && !dos_flags_on_macos {
        return Unavailable(AttributesUnavailable::NoPermissionsOnThisFilesystem);
    }
    // macOS's NTFS driver is read-only, whatever the mount flag says.
    if read_only || (os == HostOs::MacOs && raw_type == "ntfs") {
        return Unavailable(AttributesUnavailable::ReadOnlyVolume);
    }
    if dos_flags_on_macos {
        return Available(AttributeModel {
            mode: false,
            flags: UserFlags::HIDDEN,
            dos: DosAttributes::NONE,
        });
    }
    if !is(POSIX_TYPES) {
        return Unavailable(AttributesUnavailable::UnknownFilesystem);
    }
    // Only APFS and HFS+ keep the BSD flags Finder shows; Linux's `chattr` needs root.
    let flags = if os == HostOs::MacOs && (raw_type == "apfs" || raw_type == "hfs") {
        UserFlags::LOCKED.union(UserFlags::HIDDEN)
    } else {
        UserFlags::NONE
    };
    Available(AttributeModel {
        mode: true,
        flags,
        dos: DosAttributes::NONE,
    })
}

/// `Volume::attribute_model_at` for a path the volume placed (`os_path`), asked of its
/// sibling's `probe` (blocking, and a stalled mount can hang it); one it couldn't place offers
/// nothing.
pub(crate) async fn model_on_pool(
    path: Result<std::path::PathBuf, cmdr_fs::volume::VolumeError>,
    probe: fn(&std::path::Path) -> AttributeModelAnswer,
) -> AttributeModelAnswer {
    let Ok(path) = path else {
        return AttributeModelAnswer::Unavailable(AttributesUnavailable::NotSupportedHere);
    };
    tokio::task::spawn_blocking(move || probe(&path))
        .await
        .expect("spawn_blocking attribute model closure doesn't panic and the task is uncancelable")
}

/// `Volume::read_attributes`: an `lstat` on the blocking pool.
pub(crate) async fn read_on_pool(
    path: Result<std::path::PathBuf, cmdr_fs::volume::VolumeError>,
) -> Result<AttributeState, cmdr_fs::volume::VolumeError> {
    let path = path?;
    tokio::task::spawn_blocking(move || {
        cmdr_fs::metadata::read_local_attributes(&path).map_err(|e| cmdr_fs::volume::VolumeError::from_io_at(&e, &path))
    })
    .await
    .expect("spawn_blocking attribute read closure doesn't panic and the task is uncancelable")
}

/// `Volume::write_attributes`: the host write on the blocking pool.
pub(crate) async fn write_on_pool(
    path: Result<std::path::PathBuf, cmdr_fs::volume::VolumeError>,
    target: AttributeState,
) -> Result<AttributeState, AttributeWriteError> {
    let path = path.map_err(|e| AttributeWriteError::untouched(AttributeRefusal::Volume(e)))?;
    tokio::task::spawn_blocking(move || cmdr_fs::metadata::write_local_attributes(&path, &target))
        .await
        .expect("spawn_blocking attribute write closure doesn't panic and the task is uncancelable")
}

#[cfg(test)]
#[path = "attributes_test.rs"]
mod tests;
