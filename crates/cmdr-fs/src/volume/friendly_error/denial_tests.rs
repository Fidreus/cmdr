//! Who refused a path on this Mac: the permission-denied split for a native path,
//! driven through `local_denial_listing_error` with the probes faked, because the
//! interesting branches need a live `nfs`/`smbfs` mount (and a server refusing it)
//! that CI can't provide. `DETAILS.md` § The permission-denied split has the rules.

use std::cell::Cell;

use super::volume_error::{LocalDenial, local_denial_listing_error};
use super::*;
use crate::os_error::OsErrorClass;
use crate::tcc_paths::NetworkFilesystem;

const PATH: &str = "/Volumes/testshare/photos";

/// The server the faked NFS share was mounted from, as the mount table names it.
fn testnas_source() -> NfsMountSource {
    NfsMountSource::from_mounted_from("testnas.local:/share/Public").expect("a `host:/export` reads")
}

fn classify(
    class: OsErrorClass,
    share: Option<NetworkFilesystem>,
    share_root_refuses: bool,
    tcc_plausible: bool,
) -> ListingError {
    local_denial_listing_error(
        PATH,
        "denied".into(),
        LocalDenial {
            class: Some(class),
            share,
            nfs_source: share
                .filter(|fs| *fs == NetworkFilesystem::Nfs)
                .map(|_| testnas_source()),
            share_root_refuses: &|| share_root_refuses,
            tcc_plausible: &|| tcc_plausible,
        },
    )
}

/// The #1651 repro: a `secure` export answers an insecure port with `NFS3ERR_PERM`
/// (`EPERM`) on every request, so the share's root refuses too. The server refused
/// this Mac; no System Settings pane changes that.
#[test]
fn an_nfs_share_refusing_this_mac_is_the_servers_answer() {
    for class in [OsErrorClass::NotPermitted, OsErrorClass::AccessDenied] {
        let listing = classify(class, Some(NetworkFilesystem::Nfs), true, true);
        match &listing.reason {
            ListingErrorReason::NfsMountRefused { path, mounted_from } => {
                assert_eq!(path, PATH);
                assert_eq!(
                    mounted_from.as_ref(),
                    Some(&testnas_source()),
                    "the error screen opens this server in Servers"
                );
            }
            other => panic!("{class:?}: expected NfsMountRefused, got {other:?}"),
        }
        assert_eq!(listing.category, ErrorCategory::NeedsAction);
        assert_eq!(listing.action_kind, None, "System Settings holds no grant for this");
        assert!(
            listing.retry_hint,
            "once the server lets this Mac in again, the same folder opens"
        );
    }
}

/// An NFS share whose root opens refuses only this folder: the folder's own
/// permissions on the server, the mounted-share reason.
#[test]
fn an_nfs_share_refusing_one_folder_is_its_permissions() {
    let listing = classify(OsErrorClass::NotPermitted, Some(NetworkFilesystem::Nfs), false, false);
    assert!(
        matches!(listing.reason, ListingErrorReason::RemotePermissionDenied { .. }),
        "{:?}",
        listing.reason
    );
}

/// TCC answers `EPERM` only (`cmdr-index`'s `scanner/refusal.rs` has the probe), so an
/// `EACCES` on a mounted share is the server's, even at a shut-looking root.
#[test]
fn eacces_on_a_mounted_share_is_never_macos_privacy() {
    for fs in [NetworkFilesystem::Smb, NetworkFilesystem::Afp] {
        let listing = classify(OsErrorClass::AccessDenied, Some(fs), true, true);
        assert!(
            matches!(listing.reason, ListingErrorReason::RemotePermissionDenied { .. }),
            "{fs:?}: {:?}",
            listing.reason
        );
        assert_eq!(listing.action_kind, None);
    }
}

/// `EPERM` on an SMB share whose gate is shut is still macOS privacy: the
/// Network Volumes grant is the fix there.
#[test]
fn eperm_on_a_shut_smb_gate_stays_macos_privacy() {
    let listing = classify(OsErrorClass::NotPermitted, Some(NetworkFilesystem::Smb), true, true);
    assert!(
        matches!(listing.reason, ListingErrorReason::TccRestricted { .. }),
        "{:?}",
        listing.reason
    );
    assert_eq!(listing.action_kind, Some(ErrorActionKind::OpenPrivacySettings));
}

/// A local disk keeps its System Settings advice, and never probes a share.
#[test]
fn a_local_disk_keeps_the_system_settings_advice() {
    let probed = Cell::new(false);
    let listing = local_denial_listing_error(
        "/Users/test_user_1/Documents",
        "denied".into(),
        LocalDenial {
            class: Some(OsErrorClass::NotPermitted),
            share: None,
            nfs_source: None,
            share_root_refuses: &|| {
                probed.set(true);
                true
            },
            tcc_plausible: &|| true,
        },
    );
    assert!(matches!(listing.reason, ListingErrorReason::TccRestricted { .. }));
    assert!(!probed.get(), "no share, so no share root to probe");

    let plain = classify(OsErrorClass::AccessDenied, None, false, false);
    assert!(matches!(plain.reason, ListingErrorReason::PermissionDenied { .. }));
}

/// TCC's probe reads the share root, which a refusing NFS server refuses with the same
/// `EPERM`, so it can't tell the two apart on NFS. It must never be asked there, or a
/// server refusal would route back to the privacy advice (#1651).
#[test]
fn an_nfs_share_never_asks_the_tcc_probe() {
    for root_refuses in [true, false] {
        let listing = local_denial_listing_error(
            PATH,
            "denied".into(),
            LocalDenial {
                class: Some(OsErrorClass::NotPermitted),
                share: Some(NetworkFilesystem::Nfs),
                nfs_source: None,
                share_root_refuses: &|| root_refuses,
                tcc_plausible: &|| panic!("the TCC probe can't tell a refusing NFS server from a shut gate"),
            },
        );
        assert_ne!(listing.action_kind, Some(ErrorActionKind::OpenPrivacySettings));
    }
}

/// An NFS mount's `f_mntfromname` names its server and export: the host the error
/// screen hands to Servers, ❌ never one the server was asked for.
#[test]
fn an_nfs_mount_source_reads_its_host_and_export() {
    let read = |from: &str| NfsMountSource::from_mounted_from(from).map(|s| (s.host, s.export));
    let pair = |host: &str, export: &str| Some((host.to_string(), export.to_string()));
    assert_eq!(
        read("testnas.local:/share/Public"),
        pair("testnas.local", "/share/Public")
    );
    assert_eq!(read("192.0.2.10:/volume1/data"), pair("192.0.2.10", "/volume1/data"));
    assert_eq!(read("testnas.local:/"), pair("testnas.local", "/"));
    assert_eq!(read("[fe80::1]:/share"), pair("fe80::1", "/share"));
    assert_eq!(read("fe80::1:/share"), pair("fe80::1", "/share"));
    // Shapes that name no server: an automounter map, a missing host or export.
    for from in [
        "map auto_nfs",
        ":/share",
        "testnas.local:",
        "testnas.local",
        "[fe80::1]",
        "",
    ] {
        assert_eq!(read(from), None, "{from:?}");
    }
}
