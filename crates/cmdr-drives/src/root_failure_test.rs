//! [`note_root_failure`] over a registry of its own: which failures move a volume to its other mount.

#![cfg(unix)] // POSIX-only: mount roots under `/Volumes`, and `libc` errno numbers.

use std::sync::Arc;

use cmdr_fs::app_path;
use cmdr_fs::testing::test_volume_id;
use cmdr_fs::volume::host::VolumeHost;
use cmdr_local::LocalPosixVolume;

use super::note_root_failure;
use cmdr_fs::volume::{Volume, VolumeError};
use cmdr_network::testing::{OwnNetwork, Said};

/// A local volume for a registry cell, which never reaches the panes.
fn local_volume(name: &str, root: &str) -> Arc<dyn Volume> {
    Arc::new(LocalPosixVolume::local_folder(name, root, VolumeHost::detached()))
}

#[test]
fn a_failed_operation_promotes_only_on_an_errno_that_proves_the_mount_is_gone() {
    let own = OwnNetwork::new();
    let id = "cmdr-test-stale-errno-share";
    let manager = own.live.registry;
    manager.register(
        &test_volume_id(id),
        local_volume("testshare", "/Volumes/cmdr-test-stale"),
    );
    manager.register(
        &test_volume_id(id),
        local_volume("testshare", "/Volumes/cmdr-test-stale-1"),
    );

    // A missing file says nothing about the mount.
    note_root_failure(
        &own.live,
        &test_volume_id(id),
        &VolumeError::IoError {
            message: "no such file".into(),
            raw_os_error: Some(libc::ENOENT),
        },
    );
    assert_eq!(
        manager.get(id).expect("registered").root(),
        app_path!("/Volumes/cmdr-test-stale"),
        "an ordinary file error must not rotate a healthy volume's root"
    );

    note_root_failure(
        &own.live,
        &test_volume_id(id),
        &VolumeError::IoError {
            message: "socket is not connected".into(),
            raw_os_error: Some(libc::ENOTCONN),
        },
    );
    assert_eq!(
        manager.get(id).expect("still registered").root(),
        app_path!("/Volumes/cmdr-test-stale-1"),
        "a stale-mount errno moves the volume to the mount that still answers"
    );
    assert_eq!(
        own.news.said(),
        [Said::VolumesChanged],
        "the switcher hears of the move, and of nothing else"
    );
}
