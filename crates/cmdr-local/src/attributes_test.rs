use super::{HostOs, model_for};
use cmdr_fs::metadata::{AttributeModel, AttributeModelAnswer, AttributesUnavailable, DosAttributes, UserFlags};

use AttributeModelAnswer::{Available, Unavailable};
use AttributesUnavailable::{NoPermissionsOnThisFilesystem, ReadOnlyVolume, ThroughOsMount, UnknownFilesystem};

const MAC_FLAGS: AttributeModel = AttributeModel {
    mode: true,
    flags: UserFlags::LOCKED.union(UserFlags::HIDDEN),
    dos: DosAttributes::NONE,
};

#[test]
fn posix_filesystems_offer_the_mode_and_macos_adds_its_flags_on_apfs_and_hfs() {
    assert_eq!(model_for(Some("apfs"), false, HostOs::MacOs), Available(MAC_FLAGS));
    assert_eq!(model_for(Some("hfs"), false, HostOs::MacOs), Available(MAC_FLAGS));
    for raw in ["nfs", "tmpfs"] {
        assert_eq!(
            model_for(Some(raw), false, HostOs::MacOs),
            Available(AttributeModel::POSIX),
            "{raw} on macOS keeps modes, but no flags Finder shows"
        );
    }
    for raw in [
        "ext4", "ext3", "ext2", "btrfs", "xfs", "zfs", "nfs", "nfs4", "tmpfs", "overlay", "f2fs",
    ] {
        assert_eq!(
            model_for(Some(raw), false, HostOs::Linux),
            Available(AttributeModel::POSIX),
            "{raw} on Linux: the mode only (`chattr` needs root)"
        );
    }
}

/// The Linux E2E container's `/tmp` is on `overlay` (or `tmpfs`): greyed there, the
/// command would be untestable on Linux.
#[test]
fn the_linux_container_filesystems_are_posix() {
    assert_eq!(
        model_for(Some("overlay"), false, HostOs::Linux),
        Available(AttributeModel::POSIX)
    );
    assert_eq!(
        model_for(Some("tmpfs"), false, HostOs::Linux),
        Available(AttributeModel::POSIX)
    );
}

#[test]
fn fat_and_exfat_keep_no_permissions() {
    for raw in ["msdos", "exfat"] {
        assert_eq!(
            model_for(Some(raw), false, HostOs::MacOs),
            Unavailable(NoPermissionsOnThisFilesystem)
        );
    }
    assert_eq!(
        model_for(Some("vfat"), false, HostOs::Linux),
        Unavailable(NoPermissionsOnThisFilesystem)
    );
}

#[test]
fn an_os_mounted_share_points_at_the_direct_connection() {
    assert_eq!(
        model_for(Some("smbfs"), false, HostOs::MacOs),
        Unavailable(ThroughOsMount)
    );
    assert_eq!(
        model_for(Some("cifs"), false, HostOs::Linux),
        Unavailable(ThroughOsMount)
    );
    assert_eq!(
        model_for(Some("smbfs"), true, HostOs::MacOs),
        Unavailable(ThroughOsMount),
        "the better way in wins over the mount's flag"
    );
}

#[test]
fn a_read_only_mount_offers_nothing_whatever_its_type() {
    assert_eq!(
        model_for(Some("apfs"), true, HostOs::MacOs),
        Unavailable(ReadOnlyVolume)
    );
    assert_eq!(
        model_for(Some("ext4"), true, HostOs::Linux),
        Unavailable(ReadOnlyVolume)
    );
    assert_eq!(
        model_for(Some("ntfs"), false, HostOs::MacOs),
        Unavailable(ReadOnlyVolume),
        "macOS's NTFS driver is read-only"
    );
}

#[test]
fn an_unknown_or_unprobed_filesystem_offers_nothing() {
    assert_eq!(model_for(None, false, HostOs::MacOs), Unavailable(UnknownFilesystem));
    assert_eq!(
        model_for(Some("fuse.sshfs"), false, HostOs::Linux),
        Unavailable(UnknownFilesystem)
    );
    assert_eq!(
        model_for(Some("webdav"), false, HostOs::MacOs),
        Unavailable(UnknownFilesystem)
    );
}

#[test]
fn windows_disks_offer_the_four_dos_attributes() {
    for raw in ["NTFS", "ReFS", "FAT", "FAT32", "exFAT"] {
        assert_eq!(
            model_for(Some(raw), false, HostOs::Windows),
            Available(AttributeModel::DOS),
            "{raw}"
        );
    }
    assert_eq!(
        model_for(Some("NTFS"), true, HostOs::Windows),
        Unavailable(ReadOnlyVolume)
    );
    assert_eq!(model_for(None, false, HostOs::Windows), Unavailable(UnknownFilesystem));
    assert_eq!(
        model_for(Some("CDFS"), false, HostOs::Windows),
        Unavailable(UnknownFilesystem)
    );
}
