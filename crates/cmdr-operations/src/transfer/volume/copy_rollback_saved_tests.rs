//! A Rollback after another app saved a copied file again at the very same size, while the copy was
//! still running: the save stays, and what nobody touched goes.

use super::*;
use crate::event_sinks::CollectorEventSink;
use crate::testing::TestOperations;
use crate::types::{CancelRollback, WriteConflictResolvedEvent, WriteErrorEvent, WriteSourceItemDoneEvent};
use cmdr_fs::app_path;
use cmdr_fs::testing::test_volume_id;
use cmdr_fs::volume::{InMemoryVolume, TaggedBy};
use cmdr_operation_log::types::SkipReason;

/// When the originals were saved, days before anything here.
const SAVED: u64 = 1_700_000_000;

/// What the other app writes: as long as every original here.
const THEIRS: &[u8] = b"theirs";

/// Once `after` is done, saves `saved` again on the destination, dated `at`, and rolls back.
struct SavesThenRollsBack {
    inner: CollectorEventSink,
    intent: crate::state::IntentCell,
    dest: Arc<InMemoryVolume>,
    after: &'static str,
    saved: Vec<&'static AppPath>,
    at: u64,
}

impl OperationEventSink for SavesThenRollsBack {
    fn emit_source_item_done(&self, event: WriteSourceItemDoneEvent) {
        if event.source_path == self.after {
            for path in &self.saved {
                self.dest.replace_file_from_outside(path, THEIRS.to_vec(), self.at);
            }
            self.intent.set_for_test(OperationIntent::RollingBack);
        }
    }
    fn emit_settled(&self, e: crate::types::WriteSettledEvent) {
        self.inner.emit_settled(e);
    }
    fn emit_progress(&self, e: WriteProgressEvent) {
        self.inner.emit_progress(e);
    }
    fn emit_complete(&self, e: WriteCompleteEvent) {
        self.inner.emit_complete(e);
    }
    fn emit_cancelled(&self, e: WriteCancelledEvent) {
        self.inner.emit_cancelled(e);
    }
    fn emit_error(&self, e: WriteErrorEvent) {
        self.inner.emit_error(e);
    }
    fn emit_conflict(&self, e: crate::ArmedConflict) {
        self.inner.emit_conflict(e);
    }
    fn emit_conflict_resolved(&self, e: WriteConflictResolvedEvent) {
        self.inner.emit_conflict_resolved(e);
    }
    fn emit_scan_progress(&self, _e: crate::types::ScanProgressEvent) {}
    fn emit_scan_conflict(&self, _c: crate::types::ConflictInfo) {}
    fn emit_dry_run_complete(&self, _r: crate::types::DryRunResult) {}
}

/// Copies `/album` (with `one.txt` and `two.txt`), `/a.txt`, `/b.txt`, and `/z.txt` onto `dest`, and
/// rolls back once `after` is done, with `saved` saved again at `at`. All in the order picked, on one
/// driver or the other by `picked`'s length.
async fn roll_back_after_a_save(
    dest: InMemoryVolume,
    picked: &[&str],
    after: &'static str,
    saved: &[&'static AppPath],
    at: u64,
) -> (Arc<InMemoryVolume>, CancelRollback) {
    let source = Arc::new(InMemoryVolume::new("Source").with_space_info(10_000_000, 10_000_000));
    source.create_directory(app_path!("/album")).await.expect("a folder");
    for path in ["/album/one.txt", "/album/two.txt", "/a.txt", "/b.txt", "/z.txt"] {
        let path = crate::testing::app_path_buf(path);
        source.create_file(&path, b"mine!!").await.expect("an original");
        source.set_modified_at(&path, Some(SAVED));
    }
    let dest = Arc::new(dest.with_space_info(10_000_000, 10_000_000));
    let engine = TestOperations::new();
    let state = Arc::new(
        engine
            .new_operation_state(Duration::ZERO)
            .with_journal_volumes(test_volume_id("from"), test_volume_id("to")),
    );
    let events = Arc::new(SavesThenRollsBack {
        inner: CollectorEventSink::new(),
        intent: state.intent().clone(),
        dest: Arc::clone(&dest),
        after,
        saved: saved.to_vec(),
        at,
    });
    let picked: Vec<_> = picked.iter().map(|path| crate::testing::app_path_buf(path)).collect();

    let result = copy_volumes_with_progress(
        events.clone(),
        &OperationId::from_wire("op-saved-then-rolled-back"),
        &state,
        source as Arc<dyn Volume>,
        &picked,
        Arc::clone(&dest) as Arc<dyn Volume>,
        app_path!("/"),
        &VolumeCopyConfig::default(),
    )
    .await;

    assert!(result.is_err(), "rolled back: {result:?}");
    let ended = events
        .inner
        .cancelled
        .lock_ignore_poison()
        .pop()
        .expect("it said how it ended");
    (dest, ended.rollback)
}

/// Both copy drivers, a file picked by itself and one in a folder: the date gives the save away, on a
/// server that names versions and on one that doesn't.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_saved_again_at_its_size_stays_and_the_rest_goes() {
    let cases: [(&[&str], &str, &'static AppPath); 4] = [
        (&["/a.txt", "/z.txt"], "/a.txt", app_path!("/a.txt")),
        (&["/album", "/z.txt"], "/album", app_path!("/album/one.txt")),
        (&["/a.txt", "/b.txt", "/z.txt"], "/a.txt", app_path!("/a.txt")),
        (&["/album", "/b.txt", "/z.txt"], "/album", app_path!("/album/one.txt")),
    ];
    for (picked, after, saved) in cases {
        for dest in [
            InMemoryVolume::new("Dest"),
            InMemoryVolume::new("Dest").with_version_tags(TaggedBy::Write),
        ] {
            let (dest, rollback) = roll_back_after_a_save(dest, picked, after, &[saved], SAVED + 60).await;

            assert_eq!(files_on(&dest).await, [saved.wire().into_owned()], "{picked:?}");
            let kept: Vec<_> = rollback.skips.iter().map(|skips| skips.reason).collect();
            assert!(kept.contains(&SkipReason::Drift), "{picked:?}: {kept:?}");
        }
    }
}

/// A server's ETag shows a save its date can't: another one within the same second.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_save_in_the_same_second_shows_in_the_version() {
    let dest = InMemoryVolume::new("Dest").with_version_tags(TaggedBy::Write);

    let (dest, _) = roll_back_after_a_save(dest, &["/a.txt", "/z.txt"], "/a.txt", &[app_path!("/a.txt")], SAVED).await;

    assert_eq!(files_on(&dest).await, ["/a.txt"]);
}

/// With no save, every copy goes, also where a listing dates files by their upload.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rollback_nobody_saved_before_takes_everything_back() {
    let servers: [fn() -> InMemoryVolume; 3] = [
        || InMemoryVolume::new("Dest").with_version_tags(TaggedBy::Write),
        || InMemoryVolume::new("Dest").with_renames_that_redate(),
        || {
            InMemoryVolume::new("Bucket")
                .with_whole_publish()
                .with_listing_upload_time(SAVED + 1_000)
                .with_landed_times_reported()
        },
    ];
    for server in servers {
        for picked in [&["/album", "/z.txt"][..], &["/album", "/a.txt", "/b.txt", "/z.txt"]] {
            let (dest, rollback) = roll_back_after_a_save(server(), picked, "/album", &[], 0).await;
            assert_eq!(files_on(&dest).await, Vec::<String>::new(), "{picked:?}: {rollback:?}");
        }
    }
}

/// Every file on `volume`, by path.
async fn files_on(volume: &InMemoryVolume) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    let mut folders = vec![app_path!("/").to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in volume.list_directory(&folder, None).await.expect("a listing") {
            match entry.is_directory {
                true => folders.push(entry.path.clone()),
                false => files.push(entry.path.wire().into_owned()),
            }
        }
    }
    files.sort();
    files
}
