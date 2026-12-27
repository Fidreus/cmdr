//! ❗ Undoing a move to another disk that stopped while it removed its originals (#2547). A file it
//! left in both places keeps its original and loses its copy, but only while both are untouched: one
//! cell here for each case where both have to stay (`crates/cmdr-operation-log/DETAILS.md` § "A move
//! that left both files").

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use cmdr_operation_log::rollback::RollbackReport;
use cmdr_operation_log::types::{RollbackState, SkipReason};

use super::journal_tests::MoveLoop;
use super::move_stopped_count_tests::CancelsAfterTheFirstOriginal;
use crate::event_sinks::CollectorEventSink;
use crate::types::WriteOperationError;

/// When [`MoveLoop::write`] dates its files.
const SAVED: u64 = 1_700_000_000;

/// `src/a.txt` moved to `dst`, and `src/b.txt` left in both places by a Cancel.
struct LeftInBoth(MoveLoop);

impl LeftInBoth {
    fn new(op_id: &str) -> Self {
        let fixture = MoveLoop::new(op_id);
        let sources = ["a.txt", "b.txt"].map(|name| fixture.write(&format!("src/{name}"), b"the bytes"));
        Self::stopped(fixture, &sources)
    }

    /// Moves `sources` into `dst` and stops once the first of them is gone.
    fn stopped(fixture: MoveLoop, sources: &[PathBuf]) -> Self {
        std::fs::create_dir_all(fixture.path("dst")).expect("mk dst");
        let state = fixture.state();
        let _registered = fixture.engine.register_state(&fixture.op_id, Arc::clone(&state));
        let events = CancelsAfterTheFirstOriginal {
            inner: CollectorEventSink::new(),
            engine: &fixture.engine,
        };
        let result = fixture.move_cross_fs_on(&state, &events, sources, &fixture.path("dst"));
        assert!(
            matches!(result, Err(WriteOperationError::Cancelled { .. })),
            "{result:?}"
        );
        assert_eq!(fixture.op_row().rollback_state, RollbackState::Rollbackable);
        drop(events);
        Self(fixture)
    }

    fn original(&self) -> PathBuf {
        self.0.path("src/b.txt")
    }

    fn copy(&self) -> PathBuf {
        self.0.path("dst/b.txt")
    }

    async fn undo(&self) -> RollbackReport {
        self.0.attempt_rollback().await.expect("it can be undone")
    }

    /// An undo that brings `a.txt` home, leaves `b.txt` in both places as `original` and `copy`, and
    /// says `reason`.
    async fn assert_both_stay(&self, original: &str, copy: &str, reason: SkipReason) {
        let undo = self.undo().await;

        assert!(self.original().exists() && self.copy().exists(), "{undo:?}");
        assert_eq!(self.0.read("src/b.txt"), original, "{undo:?}");
        assert_eq!(self.0.read("dst/b.txt"), copy, "{undo:?}");
        assert_eq!(self.0.read("src/a.txt"), "the bytes", "the moved one came home");
        let reasons: Vec<_> = undo.skips.iter().map(|skip| (skip.reason, skip.count)).collect();
        assert_eq!(reasons, [(reason, 1)], "{undo:?}");
        assert_eq!(undo.final_state, RollbackState::PartiallyRolledBack);
    }
}

/// Writes `bytes` into the file at `path` in place, and dates it `modified`.
fn save(path: &Path, bytes: &str, modified: u64) {
    std::fs::write(path, bytes).expect("the file saves");
    let file = std::fs::File::options().write(true).open(path).expect("opens");
    file.set_modified(UNIX_EPOCH + Duration::from_secs(modified))
        .expect("dates");
}

/// Puts another file with `bytes` in the place of the one at `path`, at the same date.
fn replace(path: &Path, bytes: &str) {
    let temp = path.with_extension("saving");
    save(&temp, bytes, SAVED);
    std::fs::rename(&temp, path).expect("rename into place");
}

/// Files, one inside a folder, and a link: everything is as before the move.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_undo_takes_the_copies_of_originals_that_never_left() {
    let fixture = MoveLoop::new("op-left-in-both");
    let mut sources = vec![
        fixture.write("src/a.txt", b"moved"),
        fixture.write("src/b.txt", b"in both places"),
    ];
    fixture.write("src/folder/inner/c.txt", b"in a folder");
    sources.push(fixture.path("src/folder"));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("a.txt", fixture.path("src/link")).expect("a link");
        sources.push(fixture.path("src/link"));
    }
    let names = fixture.names_in("src");
    let left = LeftInBoth::stopped(fixture, &sources);
    assert!(left.0.exists("dst/folder/inner/c.txt"), "it landed");

    let undo = left.undo().await;

    assert_eq!(undo.skipped, 0, "{undo:?}");
    assert_eq!(undo.final_state, RollbackState::RolledBack);
    assert_eq!(left.0.names_in("dst"), Vec::<String>::new(), "{undo:?}");
    assert_eq!(left.0.names_in("src"), names);
    assert_eq!(left.0.read("src/a.txt"), "moved");
    assert_eq!(left.0.read("src/b.txt"), "in both places");
    assert_eq!(left.0.read("src/folder/inner/c.txt"), "in a folder");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_edited_original_keeps_both() {
    let left = LeftInBoth::new("op-original-edited");
    save(&left.original(), "edited by them", SAVED + 60);

    left.assert_both_stay("edited by them", "the bytes", SkipReason::HomeChanged)
        .await;
}

/// The same size and date, saved the way most apps do.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_file_in_the_originals_place_keeps_both() {
    let left = LeftInBoth::new("op-original-replaced");
    if !crate::local_disk::keeps_node_identity(&left.original()) {
        return;
    }
    replace(&left.original(), "THE BYTES");

    left.assert_both_stay("THE BYTES", "the bytes", SkipReason::HomeChanged)
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_edited_copy_keeps_both() {
    let left = LeftInBoth::new("op-copy-edited");
    save(&left.copy(), "edited by them", SAVED + 60);

    left.assert_both_stay("the bytes", "edited by them", SkipReason::MovedCopyChanged)
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_file_in_the_copys_place_keeps_both() {
    let left = LeftInBoth::new("op-copy-replaced");
    if !crate::local_disk::keeps_node_identity(&left.copy()) {
        return;
    }
    replace(&left.copy(), "THE BYTES");

    left.assert_both_stay("the bytes", "THE BYTES", SkipReason::MovedCopyChanged)
        .await;
}

/// A tag editor saves in place at the same size and puts the date back: no look tells, on either
/// side, but the bytes do.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn other_bytes_behind_an_untouched_look_keep_both() {
    let left = LeftInBoth::new("op-original-other-bytes");
    save(&left.original(), "THE BYTES", SAVED);
    left.assert_both_stay("THE BYTES", "the bytes", SkipReason::BothKept)
        .await;

    let left = LeftInBoth::new("op-copy-other-bytes");
    save(&left.copy(), "THE BYTES", SAVED);
    left.assert_both_stay("the bytes", "THE BYTES", SkipReason::BothKept)
        .await;
}

/// Tags put on the copy since are nowhere else.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tagged_copy_keeps_both() {
    let left = LeftInBoth::new("op-copy-tagged");
    let red = cmdr_fs::entry::TagRef {
        name: "Red".into(),
        color: 6,
    };
    cmdr_fs::testing::metadata_fixture::set_finder_tags(&left.copy(), &[red]);

    left.assert_both_stay("the bytes", "the bytes", SkipReason::BothKept)
        .await;
}

/// The person deleted the originals and linked their folder to the copies: "the original" is the
/// copy, the only one there is. The link looks older than the move.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_originals_folder_that_is_a_link_to_the_copies_keeps_the_only_one() {
    let left = LeftInBoth::new("op-linked-home");
    let fixture = &left.0;
    std::fs::remove_dir_all(fixture.path("src")).expect("delete the originals");
    let link = fixture.path("link");
    std::os::unix::fs::symlink(fixture.path("dst"), &link).expect("a link");
    let touched = std::process::Command::new("touch")
        .args(["-h", "-t", "202001010000"])
        .arg(&link)
        .status()
        .expect("touch runs");
    assert!(touched.success());
    std::fs::rename(&link, fixture.path("src")).expect("move the link into its place");

    let undo = left.undo().await;

    assert_eq!(fixture.read("dst/b.txt"), "the bytes", "{undo:?}");
    assert_eq!(fixture.read("dst/a.txt"), "the bytes", "{undo:?}");
    assert_eq!(undo.reversed, 0, "{undo:?}");
}

/// An app that quit before the move could write down what it read has nothing to know the original
/// by. Neither does a move from an older version.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_record_both_stay() {
    let left = LeftInBoth::new("op-no-record");
    left.0.log.writer().flush_blocking().expect("flush");
    let conn = cmdr_fs::sqlite_util::open(left.0.log.db()).expect("open the journal");
    conn.execute("UPDATE operation_items SET came_home = NULL", [])
        .expect("forget the records");
    drop(conn);

    left.assert_both_stay("the bytes", "the bytes", SkipReason::RestoreTargetOccupied)
        .await;
}

/// The original is gone by now, so the copy is the only one left, and it comes home.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_original_deleted_since_is_brought_back() {
    let left = LeftInBoth::new("op-original-deleted");
    std::fs::remove_file(left.original()).expect("delete it");

    let undo = left.undo().await;

    assert_eq!(undo.skipped, 0, "{undo:?}");
    assert_eq!(left.0.read("src/b.txt"), "the bytes");
    assert!(!left.copy().exists());
}
