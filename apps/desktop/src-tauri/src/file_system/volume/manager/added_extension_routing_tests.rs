//! Routing an archive whose extension the person added in Settings › Opening files
//! (`.ktmod`): its bytes decide the format, which is registered and drives
//! writability; no format means it stays a plain file. A built-in they removed is a
//! plain file too, and an edit to the table drops the routes it no longer names.
//! The byte detection itself is `cmdr-archive`'s (`detect_test.rs`).

use std::sync::Arc;

use cmdr_archive::ArchiveFormat;
use cmdr_archive::test_fixtures::{build_solid_7z, build_stored_rar, build_zip, stored};
use cmdr_fs::app_path::{AppPath, AppPathBuf, RelativeAppPath};
use cmdr_fs::archive_format::{ArchiveExtensionOverrides, set_archive_extensions};
use cmdr_fs::testing::AppTestDir;
use cmdr_fs::testing::archive_extensions::ScopedArchiveExtensions;

use super::{ArchiveWritability, VolumeManager};
use crate::file_system::volume::{InMemoryVolume, RoutedKind, Volume};
use crate::ignore_poison::IgnorePoison;

fn at(root: &AppPath, inner: &str) -> AppPathBuf {
    root.join_relative(RelativeAppPath::new(inner).expect("a relative inner path"))
        .expect("joins under the root")
}

/// A local test folder holding `name` with `bytes`, and a manager whose `root` is it.
fn on_disk(name: &str, bytes: &[u8]) -> (AppTestDir, AppPathBuf, VolumeManager) {
    let dir = AppTestDir::new("added-extension-routing");
    std::fs::write(dir.native().join(name), bytes).expect("write the file");
    let path = at(dir.app_path(), name);
    let manager = VolumeManager::new();
    manager.register("root", Arc::new(InMemoryVolume::new("Root").with_local_fs_access()));
    (dir, path, manager)
}

async fn names_in(volume: &dyn Volume, path: &AppPath) -> Vec<String> {
    let mut names: Vec<String> = volume
        .list_directory(path, None)
        .await
        .expect("lists")
        .iter()
        .map(|entry| entry.name.wire().into_owned())
        .collect();
    names.sort();
    names
}

fn format_of(volume: &Arc<dyn Volume>) -> ArchiveFormat {
    volume
        .as_any()
        .downcast_ref::<cmdr_archive::ArchiveVolume>()
        .expect("an archive volume")
        .format()
}

#[tokio::test]
async fn an_added_name_whose_bytes_are_a_zip_browses_and_is_writable() {
    let _edits = ScopedArchiveExtensions::new(&["ktmod"], &[]);
    let (_dir, ktmod, manager) = on_disk("mod.ktmod", &build_zip(&[stored("textures/a.png", "fake")]));

    let resolved = manager.resolve_to_list("root", &ktmod).await;
    assert_eq!(resolved.routed, Some(RoutedKind::Archive));
    let volume = resolved.volume.expect("the archive volume");
    assert_eq!(
        format_of(&volume),
        ArchiveFormat::Zip,
        "registered with the bytes' format"
    );
    assert_eq!(names_in(volume.as_ref(), &ktmod).await, ["textures"]);
    assert!(
        manager
            .path_is_inside_archive("root", &at(&ktmod, "textures/a.png"))
            .await
    );
    assert_eq!(
        manager.archive_writability("root", &ktmod).await,
        ArchiveWritability::Writable
    );
    assert_eq!(
        manager.archive_writability("root", &at(&ktmod, "textures")).await,
        ArchiveWritability::Writable,
        "a path inside it asks about the archive"
    );
}

#[tokio::test]
async fn an_added_name_whose_bytes_are_a_7z_browses_read_only() {
    let _edits = ScopedArchiveExtensions::new(&["ktmod"], &[]);
    let (_dir, ktmod, manager) = on_disk("packed.ktmod", &build_solid_7z(&[("readme.txt", b"fake readme")]));

    let resolved = manager.resolve_to_list("root", &ktmod).await;
    assert_eq!(resolved.routed, Some(RoutedKind::Archive));
    let volume = resolved.volume.expect("the archive volume");
    assert_eq!(format_of(&volume), ArchiveFormat::SevenZ);
    assert_eq!(names_in(volume.as_ref(), &ktmod).await, ["readme.txt"]);
    assert_eq!(
        manager.archive_writability("root", &ktmod).await,
        ArchiveWritability::ReadOnly
    );
}

#[tokio::test]
async fn an_added_name_whose_bytes_are_text_stays_a_plain_file() {
    let _edits = ScopedArchiveExtensions::new(&["ktmod"], &[]);
    let (_dir, ktmod, manager) = on_disk("notes.ktmod", b"plain fake notes, no archive here");

    assert!(!manager.resolve_to_list("root", &ktmod).await.is_routed());
    assert!(!manager.resolve("root", &at(&ktmod, "inner")).await.is_routed());
    assert!(!manager.path_crosses_archive_boundary("root", &ktmod).await);
    assert_eq!(
        manager.archive_writability("root", &ktmod).await,
        ArchiveWritability::NotAnArchive
    );
}

#[tokio::test]
async fn a_removed_built_in_is_a_plain_file() {
    let _edits = ScopedArchiveExtensions::new(&[], &["cbr"]);
    let (_dir, comic, manager) = on_disk("issue_1.cbr", &build_stored_rar(&[("page1.jpg", b"fake page")]));

    assert!(!manager.resolve_to_list("root", &comic).await.is_routed());
    assert_eq!(
        manager.archive_writability("root", &comic).await,
        ArchiveWritability::NotAnArchive
    );
}

#[tokio::test]
async fn an_added_name_inside_an_archive_routes_by_its_bytes_too() {
    let _edits = ScopedArchiveExtensions::new(&["ktmod"], &[]);
    let inner = build_zip(&[stored("a.txt", "fake")]);
    let (_dir, outer, manager) = on_disk(
        "outer.zip",
        &build_zip(&[stored("mod.ktmod", inner), stored("notes.ktmod", "plain fake notes")]),
    );

    let nested = manager.resolve_to_list("root", &at(&outer, "mod.ktmod")).await;
    assert_eq!(nested.routed, Some(RoutedKind::NestedArchive));
    assert_eq!(
        format_of(&nested.volume.expect("the nested archive")),
        ArchiveFormat::Zip
    );
    let plain = manager.resolve_to_list("root", &at(&outer, "notes.ktmod")).await;
    assert_eq!(
        plain.routed,
        Some(RoutedKind::Archive),
        "a text file stays a file of the outer zip"
    );
}

#[tokio::test]
async fn removing_an_added_extension_drops_the_route_it_registered() {
    let edits = ScopedArchiveExtensions::new(&["ktmod"], &[]);
    let (_dir, ktmod, manager) = on_disk("mod.ktmod", &build_zip(&[stored("a.txt", "fake")]));
    let routed = manager.resolve_to_list("root", &ktmod).await;
    let archive = routed.volume.expect("the archive volume");
    let registered = |manager: &VolumeManager| {
        manager
            .archive_lru
            .lock_ignore_poison()
            .iter()
            .filter(|id| manager.get(id).is_some_and(|volume| Arc::ptr_eq(&volume, &archive)))
            .count()
    };
    assert_eq!(registered(&manager), 1);

    // The person takes `.ktmod` off the list (still inside the scoped edit, so no
    // other test sees the table in between).
    set_archive_extensions(&ArchiveExtensionOverrides::default());
    manager.unregister_archives_no_longer_named();
    assert_eq!(registered(&manager), 0, "no route keeps serving it as a folder");
    assert!(!manager.resolve_to_list("root", &ktmod).await.is_routed());
    drop(edits);
}
