//! The parent-aware boundary confirm, on `InMemoryVolume` parents: local ones
//! (`with_local_fs_access`, confirming on a real temp file) and remote ones
//! (confirming through the store's own `get_metadata` + `read_range`).

use cmdr_fs::app_path;
use cmdr_fs::app_path::{AppPath, AppPathBuf, RelativeAppPath, RelativeAppPathBuf};
use cmdr_fs::testing::AppTestDir;

use cmdr_fs::volume::{InMemoryVolume, Volume, VolumeError};

use super::{confirm_archive_boundary_on_parent, confirm_remote_archive_boundary};
use crate::ArchiveFormat;
use crate::testing::at;

const ZIP_BYTES: &[u8] = b"PK\x03\x04not-a-real-archive-body";

/// A remote parent (no local FS access) holding `bytes` at `path`.
async fn remote_parent_with(path: &AppPath, bytes: &[u8]) -> InMemoryVolume {
    remote_volume_with(InMemoryVolume::new("Remote"), path, bytes).await
}

async fn remote_volume_with(parent: InMemoryVolume, path: &AppPath, bytes: &[u8]) -> InMemoryVolume {
    parent.create_file(path, bytes).await.expect("seed the remote file");
    parent
}

/// The confirm's answer for a zip at `archive` and `inner` inside it.
fn split(archive: &AppPath, inner: &str) -> Option<(AppPathBuf, RelativeAppPathBuf, ArchiveFormat)> {
    split_as(archive, inner, ArchiveFormat::Zip)
}

fn split_as(
    archive: &AppPath,
    inner: &str,
    format: ArchiveFormat,
) -> Option<(AppPathBuf, RelativeAppPathBuf, ArchiveFormat)> {
    let inner = RelativeAppPath::new(inner).expect("a relative inner path").to_owned();
    Some((archive.to_owned(), inner, format))
}

/// A scratch dir holding `name` with `bytes`, and that file's app path.
fn on_disk(name: &str, bytes: &[u8]) -> (AppTestDir, AppPathBuf) {
    let dir = AppTestDir::new("archive-boundary");
    std::fs::write(dir.native().join(name), bytes).expect("write the file");
    let path = at(dir.app_path(), name);
    (dir, path)
}

// ---- Local parent: `std::fs` ------------------------------------------------

#[tokio::test]
async fn a_local_parent_confirms_a_real_zip_and_its_inner_paths() {
    let (dir, zip) = on_disk("bundle.zip", ZIP_BYTES);
    let parent = InMemoryVolume::new("Local").with_local_fs_access();

    assert_eq!(
        confirm_archive_boundary_on_parent(&parent, &at(&zip, "docs/readme.txt")).await,
        split(&zip, "docs/readme.txt")
    );
    // The archive file itself crosses with an empty inner path.
    assert_eq!(confirm_archive_boundary_on_parent(&parent, &zip).await, split(&zip, ""));
    assert_eq!(confirm_archive_boundary_on_parent(&parent, dir.app_path()).await, None);
}

#[tokio::test]
async fn a_local_parent_declines_a_folder_named_like_an_archive_and_a_mislabeled_file() {
    let dir = AppTestDir::new("archive-boundary");
    std::fs::create_dir(dir.native().join("folder.zip")).expect("create folder named folder.zip");
    std::fs::write(dir.native().join("notreally.zip"), b"plain text, definitely not a zip").expect("write file");
    let parent = InMemoryVolume::new("Local").with_local_fs_access();

    assert_eq!(
        confirm_archive_boundary_on_parent(&parent, &at(dir.app_path(), "folder.zip/sub")).await,
        None
    );
    assert_eq!(
        confirm_archive_boundary_on_parent(&parent, &at(dir.app_path(), "notreally.zip/x")).await,
        None
    );
}

#[tokio::test]
async fn a_local_parent_confirms_on_disk_never_through_its_own_io() {
    // The fork is `supports_local_fs_access`: a local parent holding the zip only
    // in its own store (nothing on disk) does NOT confirm.
    let dir = AppTestDir::new("archive-boundary");
    let zip = at(dir.app_path(), "only-in-the-store.zip");
    let parent = remote_volume_with(InMemoryVolume::new("Local").with_local_fs_access(), &zip, ZIP_BYTES).await;

    assert_eq!(
        confirm_archive_boundary_on_parent(&parent, &at(&zip, "inner")).await,
        None
    );
    assert!(
        parent.read_range_log().is_empty(),
        "a local confirm never reads through the parent"
    );
}

// ---- Remote parent: the parent's own I/O ------------------------------------

#[tokio::test]
async fn a_remote_parent_confirms_a_zip_through_its_own_reads() {
    let zip = app_path!("/device/bundle.zip");
    let parent = remote_parent_with(zip, ZIP_BYTES).await;

    assert_eq!(
        confirm_archive_boundary_on_parent(&parent, &at(zip, "docs/readme.txt")).await,
        split(zip, "docs/readme.txt")
    );
    assert_eq!(confirm_archive_boundary_on_parent(&parent, zip).await, split(zip, ""));
    assert_eq!(
        confirm_remote_archive_boundary(&parent, zip).await,
        Some(ArchiveFormat::Zip)
    );
    // One tar block, so a plain tar's ustar magic at offset 257 is in reach.
    assert_eq!(parent.read_range_log().first(), Some(&(0, 512)));
}

#[tokio::test]
async fn a_path_with_no_archive_component_costs_the_parent_no_read() {
    let parent = remote_parent_with(app_path!("/device/plain.txt"), b"text").await;

    assert_eq!(
        confirm_archive_boundary_on_parent(&parent, app_path!("/device/plain/dir")).await,
        None
    );
    assert!(parent.read_range_log().is_empty());
}

#[tokio::test]
async fn a_remote_folder_named_like_an_archive_declines() {
    let folder = app_path!("/device/folder.zip");
    let parent = InMemoryVolume::new("Remote");
    parent.create_directory(folder).await.expect("seed remote folder");

    assert_eq!(
        confirm_archive_boundary_on_parent(&parent, &at(folder, "sub")).await,
        None
    );
}

#[tokio::test]
async fn a_mislabeled_remote_file_declines() {
    let mislabeled = app_path!("/device/notreally.zip");
    let parent = remote_parent_with(mislabeled, b"plain text, definitely not a zip").await;

    assert_eq!(
        confirm_archive_boundary_on_parent(&parent, &at(mislabeled, "inner")).await,
        None
    );
}

#[tokio::test]
async fn a_missing_remote_archive_declines() {
    let parent = InMemoryVolume::new("Remote");

    assert_eq!(
        confirm_archive_boundary_on_parent(&parent, app_path!("/device/ghost.zip/inner")).await,
        None
    );
}

#[tokio::test]
async fn a_remote_confirm_checks_the_named_formats_magic() {
    let tgz = app_path!("/device/real.tar.gz");
    let parent = remote_parent_with(tgz, &[0x1f, 0x8b, 0x08, 0x00]).await;
    let zip_bytes_as_tgz = app_path!("/device/fake.tar.gz");
    parent
        .create_file(zip_bytes_as_tgz, ZIP_BYTES)
        .await
        .expect("seed fake tgz");

    assert_eq!(
        confirm_archive_boundary_on_parent(&parent, &at(tgz, "d/f.txt")).await,
        split_as(tgz, "d/f.txt", ArchiveFormat::Tar(crate::TarCodec::Gzip))
    );
    assert_eq!(
        confirm_archive_boundary_on_parent(&parent, zip_bytes_as_tgz).await,
        None
    );
}

#[tokio::test]
async fn a_remote_parent_without_ranged_reads_still_routes() {
    // The primitive is missing, so the file can't be ruled out: route, and the
    // archive layer refuses typed if it's truly unreadable.
    let zip = app_path!("/share/bundle.zip");
    let parent = remote_volume_with(
        InMemoryVolume::new("Remote").with_read_range_failing(VolumeError::NotSupported),
        zip,
        ZIP_BYTES,
    )
    .await;

    assert_eq!(
        confirm_archive_boundary_on_parent(&parent, &at(zip, "inner")).await,
        split(zip, "inner")
    );
}

#[tokio::test]
async fn a_transient_remote_sniff_fault_still_routes() {
    let zip = app_path!("/share/bundle.zip");
    let fault = VolumeError::IoError {
        message: "connection reset".into(),
        raw_os_error: None,
    };
    let parent = remote_volume_with(
        InMemoryVolume::new("Remote").with_read_range_failing(fault),
        zip,
        ZIP_BYTES,
    )
    .await;

    assert_eq!(
        confirm_remote_archive_boundary(&parent, zip).await,
        Some(ArchiveFormat::Zip)
    );
}

#[tokio::test]
async fn a_remote_parent_confirms_through_its_own_io_never_on_disk() {
    // A real zip on disk at the path, but a remote parent that doesn't hold it,
    // doesn't confirm: its OS mount may be hung.
    let (_dir, zip) = on_disk("only-on-disk.zip", ZIP_BYTES);
    let parent = InMemoryVolume::new("Remote");

    assert_eq!(
        confirm_archive_boundary_on_parent(&parent, &at(&zip, "inner")).await,
        None
    );
}

// ---- A name the person added: its bytes decide ------------------------------

use cmdr_fs::testing::archive_extensions::ScopedArchiveExtensions;

#[tokio::test]
async fn an_added_name_is_confirmed_as_the_format_its_bytes_say_on_a_local_or_remote_parent() {
    let _edits = ScopedArchiveExtensions::new(&["ktmod"], &[]);
    let seven_z = crate::test_fixtures::build_solid_7z(&[("a.txt", b"fake")]);

    let (_dir, zip_mod) = on_disk("zipped.ktmod", ZIP_BYTES);
    let (_dir2, seven_z_mod) = on_disk("packed.ktmod", &seven_z);
    let (_dir3, text_mod) = on_disk("notes.ktmod", b"plain fake notes, no archive");
    let local = InMemoryVolume::new("Local").with_local_fs_access();
    assert_eq!(
        confirm_archive_boundary_on_parent(&local, &at(&zip_mod, "a.txt")).await,
        split(&zip_mod, "a.txt")
    );
    assert_eq!(
        confirm_archive_boundary_on_parent(&local, &seven_z_mod).await,
        split_as(&seven_z_mod, "", ArchiveFormat::SevenZ)
    );
    assert_eq!(confirm_archive_boundary_on_parent(&local, &text_mod).await, None);

    let remote_mod = app_path!("/device/packed.ktmod");
    let remote = remote_parent_with(remote_mod, &seven_z).await;
    assert_eq!(
        confirm_remote_archive_boundary(&remote, remote_mod).await,
        Some(ArchiveFormat::SevenZ)
    );
}

#[tokio::test]
async fn an_added_name_whose_bytes_cant_be_read_stays_a_plain_file() {
    // A built-in name routes on a failed sniff (its name says the format); an added one
    // has nothing to go by.
    let _edits = ScopedArchiveExtensions::new(&["ktmod"], &[]);
    let fault = VolumeError::IoError {
        message: "connection reset".into(),
        raw_os_error: None,
    };
    let path = app_path!("/share/mod.ktmod");
    let parent = remote_volume_with(
        InMemoryVolume::new("Remote").with_read_range_failing(fault),
        path,
        ZIP_BYTES,
    )
    .await;
    assert_eq!(confirm_remote_archive_boundary(&parent, path).await, None);
}

#[tokio::test]
async fn a_removed_built_in_name_is_no_archive_candidate_at_all() {
    let _edits = ScopedArchiveExtensions::new(&[], &["zip"]);
    let zip = app_path!("/device/bundle.zip");
    let parent = remote_parent_with(zip, ZIP_BYTES).await;
    assert_eq!(
        confirm_archive_boundary_on_parent(&parent, &at(zip, "inner")).await,
        None
    );
    assert!(parent.read_range_log().is_empty(), "a plain file costs no read");
}
