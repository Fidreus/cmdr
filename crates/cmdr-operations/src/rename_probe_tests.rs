//! The "is this move a rename?" hint: yes only on evidence that every holding folder
//! shares the destination's filesystem, and no on any doubt, since a no scans (#1949).

use std::fs;
use std::path::{Path, PathBuf};

use cmdr_fs::testing::TestDir;

use super::{folders_share_destination_filesystem, holding_folders};

#[test]
fn a_folder_beside_the_destination_renames() {
    let dir = TestDir::new("rename_probe_same");
    let (src, dst) = (dir.join("src"), dir.join("dst"));
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&dst).unwrap();

    assert!(folders_share_destination_filesystem(&[src], &dst));
}

/// A move creates a missing destination, and what it creates lands on the nearest
/// existing folder's filesystem, so that folder answers.
#[test]
fn a_destination_still_to_be_created_answers_through_its_nearest_existing_folder() {
    let dir = TestDir::new("rename_probe_missing_dest");
    let src = dir.join("src");
    fs::create_dir_all(&src).unwrap();

    assert!(folders_share_destination_filesystem(&[src], &dir.join("new/deeper")));
}

#[test]
fn a_folder_that_cant_be_read_is_no_rename() {
    let dir = TestDir::new("rename_probe_unreadable");
    let dst = dir.join("dst");
    fs::create_dir_all(&dst).unwrap();

    assert!(!folders_share_destination_filesystem(&[dir.join("gone")], &dst));
}

#[test]
fn no_folders_is_no_rename() {
    let dir = TestDir::new("rename_probe_none");

    assert!(!folders_share_destination_filesystem(&[], &dir.join("x")));
}

/// A mount under a folder on the local disk is another filesystem: a move into it
/// copies, so the dialog keeps its scan. `/dev` is its own filesystem (devfs on macOS,
/// devtmpfs on Linux), a real cross-filesystem pair with nothing to mount.
#[cfg(unix)]
#[test]
fn a_folder_on_another_filesystem_is_no_rename() {
    let dir = TestDir::new("rename_probe_cross_fs");
    let dst = dir.join("dst");
    fs::create_dir_all(&dst).unwrap();

    assert!(!folders_share_destination_filesystem(&[PathBuf::from("/dev")], &dst));
    assert!(!folders_share_destination_filesystem(
        std::slice::from_ref(&dst),
        Path::new("/dev")
    ));
    // One folder off the disk is enough: every folder must share it.
    assert!(!folders_share_destination_filesystem(
        &[dir.to_path_buf(), PathBuf::from("/dev")],
        &dst
    ));
}

/// A filesystem that gives no device (the Windows-without-id case, stood in here) can't
/// prove a rename, so it scans.
#[test]
fn a_folder_with_no_identity_is_no_rename() {
    let dir = TestDir::new("rename_probe_no_identity");
    let (src, dst) = (dir.join("src"), dir.join("dst"));
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&dst).unwrap();
    let _hidden = cmdr_fs::testing::hide_identity_of(&[&src]);

    assert!(!folders_share_destination_filesystem(&[src], &dst));
}

/// The startup disk: `/Users` and `/Applications` are firmlinks into the data volume, and
/// the data volume's own spelling (`/System/Volumes/Data/...`) is the same folder, so a move
/// between any of them and the temp folder renames. The sealed system volume (`/`) and the
/// data volume form one APFS volume group that `stat` reports as ONE device, matching the
/// engine's own `is_same_filesystem`. A separate APFS volume on the same disk
/// (`/System/Volumes/VM`) is another filesystem, so a move there scans.
/// (verified on macOS 27.2.1, `stat -f %d`, 2026-12-13: `/`, `/Users`,
/// `/System/Volumes/Data`, `$TMPDIR` all 16777234; `/System/Volumes/VM` 16777230)
#[cfg(target_os = "macos")]
#[test]
fn the_startup_disk_answers_by_the_volume_each_folder_reaches() {
    let dir = TestDir::new("rename_probe_firmlink");
    let dst = dir.join("dst");
    fs::create_dir_all(&dst).unwrap();

    for firmlinked in ["/Users", "/Applications"] {
        assert!(
            folders_share_destination_filesystem(&[PathBuf::from(firmlinked)], &dst),
            "`{firmlinked}` is a firmlink into the data volume, where the temp folder lives too"
        );
    }
    let canonical = fs::canonicalize(&*dir).unwrap();
    let data_spelling = Path::new("/System/Volumes/Data").join(canonical.strip_prefix("/").unwrap());
    assert!(
        folders_share_destination_filesystem(&[data_spelling], &dst),
        "the data volume's own spelling of the same folder is the same filesystem"
    );
    assert!(
        folders_share_destination_filesystem(&[PathBuf::from("/")], &dst),
        "the system and data volumes are one volume group, one device to `stat`"
    );
    assert!(
        !folders_share_destination_filesystem(&[PathBuf::from("/System/Volumes/VM")], &dst),
        "another APFS volume on the startup disk is another filesystem"
    );
}

#[test]
fn siblings_share_one_holding_folder() {
    let sources: Vec<PathBuf> = ["/a/one", "/a/two", "/b/three", "/a/four"]
        .iter()
        .map(|native| Path::new(native).to_path_buf())
        .collect();

    assert_eq!(
        holding_folders(&sources),
        vec![PathBuf::from("/a"), PathBuf::from("/b")]
    );
}

#[test]
fn a_root_source_stands_for_itself() {
    assert_eq!(holding_folders(&[PathBuf::from("/")]), vec![PathBuf::from("/")]);
}
