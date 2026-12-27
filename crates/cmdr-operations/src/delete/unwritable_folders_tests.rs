use std::fs;
use std::path::{Path, PathBuf};

use super::{FolderFacts, blocked_sources, write_block};
use crate::state::FileInfo;
use crate::types::FolderWriteBlock::{OwnedByAnotherUser, ReadOnly};

const EPERM: i32 = 1;
const EACCES: i32 = 13;

const REFUSED: FolderFacts = FolderFacts {
    is_dir: true,
    refused: Some(EACCES),
    ours: true,
};

#[test]
fn a_refused_folder_is_read_only_when_its_ours_and_someone_elses_otherwise() {
    assert_eq!(write_block(REFUSED), Some(ReadOnly));
    let foreign = FolderFacts { ours: false, ..REFUSED };
    assert_eq!(write_block(foreign), Some(OwnedByAnotherUser));
}

#[test]
fn a_writable_folder_a_file_and_a_locked_folder_are_no_such_thing() {
    let foreign = FolderFacts { ours: false, ..REFUSED };
    assert_eq!(
        write_block(FolderFacts {
            refused: None,
            ..foreign
        }),
        None,
        "a shared folder we may write"
    );
    assert_eq!(
        write_block(FolderFacts {
            is_dir: false,
            ..foreign
        }),
        None,
        "a file moves and deletes fine"
    );
    let locked = FolderFacts {
        refused: Some(EPERM),
        ..REFUSED
    };
    assert_eq!(write_block(locked), None, "a lock has a refusal of its own");
}

/// A walk's file, whose own folder is all the rule reads.
fn file(path: &Path) -> FileInfo {
    fs::create_dir_all(path.parent().expect("a folder")).expect("its folder");
    fs::write(path, b"x").expect("a file");
    let meta = cmdr_fs::disk::symlink_metadata(path).expect("just written");
    FileInfo::new(path.to_path_buf(), PathBuf::new(), &meta)
}

/// Each selected item answers for itself, another owner's folder wins over a read-only one, and the
/// folder holding the selection is never asked about.
#[test]
fn a_mixed_selection_splits_per_item() {
    let tmp = cmdr_fs::testing::TestDir::new("unwritable_folders_split");
    let source = |name: &str| tmp.join(name);
    let sources: Vec<PathBuf> = ["clean", "ours", "both", "a.txt"].map(source).to_vec();
    let files = [
        file(&source("clean").join("in/1.txt")),
        file(&source("ours").join("closed/2.txt")),
        file(&source("both").join("closed/3.txt")),
        file(&source("both").join("root-owned/4.txt")),
        file(&source("a.txt")),
    ];
    let dirs = [
        source("clean"),
        source("clean").join("in"),
        source("ours"),
        source("ours").join("closed"),
        source("both"),
        source("both").join("closed"),
        source("both").join("root-owned"),
        // Empty: its parent can remove it, so nobody asks about it.
        source("clean").join("closed"),
    ];
    let block_at = |folder: &Path| match folder.file_name().and_then(|name| name.to_str()) {
        Some("closed") => Some(ReadOnly),
        Some("root-owned") => Some(OwnedByAnotherUser),
        _ if folder == &*tmp => panic!("not part of the delete"),
        _ => None,
    };

    let blocked = blocked_sources(&sources, &files, &dirs, &block_at, &|| false);

    let answers: Vec<_> = blocked.iter().map(|one| (one.path.clone(), one.block)).collect();
    let app = |name: &str| crate::wire_paths::engine_text(&source(name));
    assert_eq!(answers, [(app("ours"), ReadOnly), (app("both"), OwnedByAnotherUser)]);
}

/// The real thing: `chmod 555`, a walk, and a delete.
#[cfg(unix)]
mod on_disk {
    use std::os::unix::fs::PermissionsExt as _;
    use std::sync::Arc;
    use std::time::Duration;

    use cmdr_fs::ignore_poison::IgnorePoison as _;
    use cmdr_fs::testing::{TestDir, wait_until_async};
    use cmdr_operation_log::types::Initiator;

    use super::*;
    use crate::event_sinks::{CollectorEventSink, CollectorScanPreviewSink, OperationEventSink};
    use crate::testing::TestOperations;
    use crate::types::{BlockedDeleteSource, ScanPreviewPurpose, WriteOperationConfig, WriteOperationError};

    fn set_mode(folder: &Path, mode: u32) {
        fs::set_permissions(folder, fs::Permissions::from_mode(mode)).expect("chmod");
    }

    /// Runs a permanent delete of `sources` to its end.
    async fn delete(sources: &[&Path]) -> Arc<CollectorEventSink> {
        let events = Arc::new(CollectorEventSink::new());
        TestOperations::new()
            .delete_files_start(
                Arc::clone(&events) as Arc<dyn OperationEventSink>,
                sources.iter().map(|path| crate::testing::app_path_of(path)).collect(),
                WriteOperationConfig::default(),
                None,
                Initiator::User,
                None,
            )
            .await
            .expect("the delete starts");
        wait_until_async(Duration::from_secs(5), "the delete to settle", || {
            !events.settled.lock_ignore_poison().is_empty()
        })
        .await;
        events
    }

    /// The report behind this: the files before the folder that refused were gone for good.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_delete_that_would_stop_halfway_removes_nothing() {
        if cmdr_fs::testing::is_root() {
            return;
        }
        let dir = TestDir::new("unwritable_folder_delete");
        let (open, holds_closed) = (dir.join("a-open"), dir.join("b-app"));
        let closed = holds_closed.join("Contents");
        let kept = [open.join("1.txt"), holds_closed.join("2.txt"), closed.join("3.txt")];
        kept.iter().for_each(|path| drop(file(path)));
        set_mode(&closed, 0o555);

        let events = delete(&[&open, &holds_closed]).await;
        set_mode(&closed, 0o755);

        for path in &kept {
            assert!(path.exists(), "{path:?} is gone");
        }
        let errors = events.errors.lock_ignore_poison();
        let [event] = errors.as_slice() else {
            panic!("one write-error, got {errors:?}");
        };
        let WriteOperationError::FoldersNotWritable {
            path,
            item_count,
            owned_by_another_user,
            read_only,
        } = &event.error
        else {
            panic!("the typed refusal, got {:?}", event.error);
        };
        assert_eq!(*path, crate::wire_paths::engine_text(&holds_closed));
        assert_eq!((*item_count, *owned_by_another_user, *read_only), (2, 0, 1));
    }

    /// The dialog hears of it before anybody presses Delete, per selected item. A copy's walk doesn't
    /// ask: it takes nothing out of a folder.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_delete_preview_names_the_items_that_cannot_go() {
        if cmdr_fs::testing::is_root() {
            return;
        }
        let dir = TestDir::new("unwritable_folder_preview");
        let (open, holds_closed) = (dir.join("a-open"), dir.join("b-app"));
        let closed = holds_closed.join("Contents");
        file(&open.join("1.txt"));
        file(&closed.join("2.txt"));
        set_mode(&closed, 0o555);

        let mut answers = Vec::new();
        for purpose in [ScanPreviewPurpose::Delete, ScanPreviewPurpose::Transfer] {
            let sink = Arc::new(CollectorScanPreviewSink::new());
            TestOperations::new()
                .start_scan_preview(
                    Arc::clone(&sink) as Arc<_>,
                    format!("preview-{purpose:?}"),
                    vec![
                        crate::testing::app_path_of(&open),
                        crate::testing::app_path_of(&holds_closed),
                    ],
                    cmdr_fs::volume::root_volume_id(),
                    50,
                    purpose,
                    cmdr_fs::os_junk_files::OsJunkFiles::Include,
                )
                .await
                .expect("the preview starts");
            wait_until_async(Duration::from_secs(5), "the preview", || {
                !sink.complete.lock_ignore_poison().is_empty()
            })
            .await;
            answers.push(sink.complete.lock_ignore_poison()[0].blocked_sources.clone());
        }
        set_mode(&closed, 0o755);

        let blocked = BlockedDeleteSource {
            path: crate::wire_paths::engine_text(&holds_closed),
            block: ReadOnly,
        };
        assert_eq!(answers, [vec![blocked], vec![]]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_empty_read_only_folder_deletes_fine() {
        let dir = TestDir::new("unwritable_empty_folder");
        let outer = dir.join("outer");
        let empty = outer.join("empty");
        fs::create_dir_all(&empty).expect("the folders");
        set_mode(&empty, 0o555);

        let events = delete(&[&outer]).await;

        assert!(events.errors.lock_ignore_poison().is_empty());
        assert!(!outer.exists());
    }
}
