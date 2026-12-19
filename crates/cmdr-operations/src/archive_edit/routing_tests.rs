//! Tests for the shared routing primitives: the zip-only write guard and the
//! duplicate-existence oracle (including the REMOTE-parent path, which must read
//! through the parent volume, not attempt a local file open).

use super::routing::{creatable_format, ensure_zip_writable};
use super::test_support::*;
use super::*;
use crate::types::CompressFormat;
use crate::types::ReadOnlySide;

/// The guard carries the caller's side through, because a tar has the same two
/// directions a `.git` snapshot does: you can copy OUT of one but not move out
/// (the source can't delete the original), and you can't write INTO one at all.
/// Wording the first case as "choose a different destination" would name the
/// half that was fine.
#[test]
fn ensure_zip_writable_names_the_half_the_caller_was_looking_at() {
    let moving_out = ensure_zip_writable(cmdr_fs::app_path!("/x/ro.tar"), ReadOnlySide::Source)
        .expect_err("a move out of a tar is refused");
    assert!(
        matches!(
            moving_out,
            WriteOperationError::ReadOnlyDevice {
                side: ReadOnlySide::Source,
                ..
            }
        ),
        "{moving_out:?}"
    );

    let writing_in = ensure_zip_writable(cmdr_fs::app_path!("/x/ro.tar"), ReadOnlySide::Destination)
        .expect_err("a write into a tar is refused");
    assert!(
        matches!(
            writing_in,
            WriteOperationError::ReadOnlyDevice {
                side: ReadOnlySide::Destination,
                ..
            }
        ),
        "{writing_in:?}"
    );
}

/// The mutation refusal matrix: only zip is writable. Every non-zip archive
/// format (tar family + 7z) refuses with a typed `ReadOnlyDevice` at the write
/// chokepoint, so no archive-edit route ever hands a non-zip file to the
/// zip-only mutator. Path-only (extension-based), no I/O.
#[test]
fn ensure_zip_writable_allows_zip_and_refuses_read_only_formats() {
    assert!(ensure_zip_writable(cmdr_fs::app_path!("/x/writable.zip"), ReadOnlySide::Destination).is_ok());
    // A `.cbz` is a zip its owner assembled from images, so it's as writable as one.
    assert!(ensure_zip_writable(cmdr_fs::app_path!("/x/issue_1.cbz"), ReadOnlySide::Destination).is_ok());
    for name in [
        "ro.tar",
        "ro.tar.gz",
        "ro.tgz",
        "ro.tar.xz",
        "ro.txz",
        "ro.tar.bz2",
        "ro.tbz2",
        "ro.tar.zst",
        "ro.tzst",
        "ro.7z",
        "ro.rar",
        "ro.part1.rar",
        "issue_1.cbr",
        "issue_1.cb7",
        "issue_1.cbt",
    ] {
        let path = format!("/x/{name}");
        let err = ensure_zip_writable(&crate::testing::app_path_buf(&path), ReadOnlySide::Destination).expect_err(name);
        assert!(
            matches!(err, WriteOperationError::ReadOnlyDevice { .. }),
            "{name}: {err:?}"
        );
    }
}

/// A DOCUMENT container refuses every mutation, from both sides.
///
/// This is the data-safety property that makes browsing into a `.docx` safe to
/// offer at all: a user who steps inside a Word file to look around must not be
/// able to rename, delete, or paste over its parts and hand themselves a corrupt
/// document. A `.docx` is byte-identical to a zip, so nothing about the FORMAT
/// stops the zip mutator — `ArchiveFormat::Ooxml` being a separate variant is
/// the entire mechanism, and this is where it's pinned.
///
/// Every archive-edit route (create, rename, delete, copy-in, move-out) funnels
/// through this one guard, so refusing here refuses all of them. The refusal is
/// by CONSTRUCTION, not by the UI hiding buttons: it holds for an MCP call and a
/// direct IPC call just as much as for a keypress.
#[test]
fn ensure_zip_writable_refuses_every_document_container() {
    for name in [
        "report.docx",
        "sheet.xlsx",
        "deck.pptx",
        "lib.jar",
        "app.apk",
        "book.epub",
        "app.ipa",
        "addon.xpi",
        "ext.vsix",
        "pkg-1.0-py3-none-any.whl",
    ] {
        let path = format!("/x/{name}");
        for side in [ReadOnlySide::Destination, ReadOnlySide::Source] {
            let err = ensure_zip_writable(&crate::testing::app_path_buf(&path), side).expect_err(name);
            assert!(
                matches!(err, WriteOperationError::ReadOnlyDevice { .. }),
                "{name} ({side:?}): {err:?}"
            );
        }
    }
    // The control: a real `.zip` next to them stays writable, so this test fails
    // if the guard were "fixed" by refusing everything.
    assert!(ensure_zip_writable(cmdr_fs::app_path!("/x/real.zip"), ReadOnlySide::Destination).is_ok());
}

/// A zip on a server reads its inner path UNDER the archive on every host: on Windows
/// `Path::join` made `/share/a.zip\dir/x.txt`, a name no route serves, so a duplicate
/// went unseen until the edit failed. An inner `..` is no known duplicate.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_remote_archive_finds_its_inner_path() {
    use cmdr_fs::volume::{InMemoryVolume, RoutedKind};
    let engine = TestOperations::new();
    let archive = Path::new("/share/a.zip");
    let (id, _parent) = register_remote_zip(&engine, archive, &[("dir/x.txt", b"x")]).await;
    // The archive's own volume, served at the zip as the registry mounts one.
    let inside = InMemoryVolume::new("a.zip");
    inside
        .create_directory_all(cmdr_fs::app_path!("/share/a.zip/dir"))
        .await
        .expect("seed inner dir");
    inside
        .create_file(cmdr_fs::app_path!("/share/a.zip/dir/x.txt"), b"x")
        .await
        .expect("seed inner file");
    engine.volumes().route(
        cmdr_fs::app_path!("/share/a.zip"),
        RoutedKind::Archive,
        Arc::new(inside) as Arc<dyn Volume>,
    );

    let archive = cmdr_fs::app_path!("/share/a.zip");
    assert!(archive_inner_exists(engine.host(), &id, archive, "dir/x.txt").await);
    // The index's spellings of the same entry answer alike.
    for same in ["dir/x.txt/", "dir//x.txt", "./dir/x.txt"] {
        assert!(archive_inner_exists(engine.host(), &id, archive, same).await, "{same}");
    }
    assert!(!archive_inner_exists(engine.host(), &id, archive, "dir/y.txt").await);
    assert!(!archive_inner_exists(engine.host(), &id, archive, "../a.zip").await);
}

/// An inner path whose name isn't text names no entry, so it answers none, ❌ never the
/// lossy `caf\u{FFFD}` that can be a real entry (#1832). A literal escape-range character is
/// text and goes through as itself.
#[cfg(unix)]
#[test]
fn an_inner_path_with_no_text_names_no_entry() {
    use cmdr_fs::app_path::{AppNameBuf, AppPathBuf, Namer, PathArithmetic, PathFlavor, RelativeAppPath};

    // The names below an archive at `/`, as the inner path the boundary split answers.
    let inner = |path: &AppPathBuf| {
        path.strip_prefix(cmdr_fs::app_path!("/"))
            .expect("under the root")
            .into_owned()
    };
    let raw = inner(&AppPathBuf::from_native_posix(b"/dir/caf\xE9", PathFlavor::Posix).expect("a native path"));
    assert_eq!(normalize_inner_path(&raw), None);
    assert_eq!(join_inner_path(&raw, "new.txt"), None);
    let literal = AppNameBuf::from_native_text("x\u{10FEE9}", Namer::HOST).expect("one name");
    let literal = inner(&cmdr_fs::app_path!("/dir").join(&literal).expect("joins"));
    assert_eq!(normalize_inner_path(&literal).as_deref(), Some("dir/x\u{10FEE9}"));
    assert_eq!(
        join_inner_path(&literal, "new.txt").as_deref(),
        Some("dir/x\u{10FEE9}/new.txt")
    );
    let empty = RelativeAppPath::new("").expect("the archive's root");
    assert_eq!(join_inner_path(empty, "new.txt").as_deref(), Some("new.txt"));
}

/// A name the person added in Settings (`.ktmod`) has no format by name: the guard
/// answers from the format the host REGISTERED it with, the one its bytes were
/// confirmed as. A zip is writable, a 7z read-only, and a name nothing routes is
/// refused, ❌ never defaulted to a zip. The name-only guard refuses it outright.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_added_name_is_writable_only_when_its_registered_format_is_zip() {
    use cmdr_archive::{ArchiveFormat, ArchiveVolume};
    use cmdr_fs::testing::archive_extensions::ScopedArchiveExtensions;
    use cmdr_fs::volume::RoutedKind;
    use cmdr_fs::volume::host::VolumeHost;

    let _edits = ScopedArchiveExtensions::new(&["ktmod"], &[]);
    let engine = TestOperations::new();
    let (id, parent) = register_remote_zip(&engine, Path::new("/share/zipped.ktmod"), &[("a.txt", b"x")]).await;
    let zipped = cmdr_fs::app_path!("/share/zipped.ktmod");
    let packed = cmdr_fs::app_path!("/share/packed.ktmod");
    for (path, format) in [(zipped, ArchiveFormat::Zip), (packed, ArchiveFormat::SevenZ)] {
        let archive = ArchiveVolume::new_at(
            Arc::clone(&parent) as Arc<dyn Volume>,
            path.to_owned(),
            format,
            VolumeHost::detached(),
        );
        engine
            .volumes()
            .route(path, RoutedKind::Archive, Arc::new(archive) as Arc<dyn Volume>);
    }

    let side = ReadOnlySide::Destination;
    assert!(ensure_archive_writable(engine.host(), &id, zipped, side).await.is_ok());
    for path in [packed, cmdr_fs::app_path!("/share/unrouted.ktmod")] {
        let err = ensure_archive_writable(engine.host(), &id, path, side)
            .await
            .expect_err("read-only");
        assert!(matches!(err, WriteOperationError::ReadOnlyDevice { .. }), "{err:?}");
    }
    assert!(
        ensure_zip_writable(zipped, side).is_err(),
        "the name alone says no format, so it never says writable"
    );
    // A built-in name still answers by its suffix, whatever is routed.
    assert!(
        ensure_archive_writable(engine.host(), &id, cmdr_fs::app_path!("/share/real.zip"), side)
            .await
            .is_ok()
    );
}

/// Compress writes the format the BUILT-IN table names, whatever the person removed:
/// taking `.zip` off the browsable list doesn't stop a compress to `x.zip`.
#[test]
fn a_fresh_compress_names_its_format_by_the_built_in_table() {
    use cmdr_fs::testing::archive_extensions::ScopedArchiveExtensions;
    let _edits = ScopedArchiveExtensions::new(&["ktmod"], &["zip", "7z"]);
    assert!(matches!(
        creatable_format(cmdr_fs::app_path!("/x/new.zip")),
        Ok(CompressFormat::Zip)
    ));
    assert!(matches!(
        creatable_format(cmdr_fs::app_path!("/x/new.7z")),
        Ok(CompressFormat::SevenZ)
    ));
    assert!(creatable_format(cmdr_fs::app_path!("/x/new.ktmod")).is_err());
}
