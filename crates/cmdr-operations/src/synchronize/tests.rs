//! The synchronize run end to end, through `start_sync`, on in-memory volumes
//! and the local disk: what lands, what's held back and why, the order, the
//! three ways a delete goes, the refusals, and what each part journals.

use std::sync::Arc;

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_operation_log::store::{open_read_connection, read_operation};
use cmdr_operation_log::types::{Initiator, OpKind, RollbackState, SkipReason};

use super::test_support::{Rig, in_memory, verdict_for, verdicts};
use super::{SyncDeleteHow, SyncSide, SyncStep};
use crate::event_sinks::CollectorEventSink;
use crate::target_binding::TargetExpectation;
use crate::types::{SourceItemOutcome, WriteOperationError, WriteOperationType};

use SyncSide::{Left, Right};

fn done(events: &CollectorEventSink, path: &cmdr_fs::app_path::AppPath) {
    assert_eq!(
        verdict_for(events, path),
        Some((SourceItemOutcome::Done, None)),
        "{path:?}: done, got {:?}",
        verdicts(events)
    );
}

fn skipped(events: &CollectorEventSink, path: &cmdr_fs::app_path::AppPath, reason: SkipReason) {
    assert_eq!(
        verdict_for(events, path),
        Some((SourceItemOutcome::Skipped, Some(reason))),
        "{path:?}: skipped as {reason:?}, got {:?}",
        verdicts(events)
    );
}

fn completed_once(events: &CollectorEventSink) {
    assert!(
        events.errors.lock_ignore_poison().is_empty(),
        "{:?}",
        events.errors.lock_ignore_poison()
    );
    assert!(events.cancelled.lock_ignore_poison().is_empty());
    let complete = events.complete.lock_ignore_poison();
    assert_eq!(complete.len(), 1, "one terminal event");
    assert_eq!(complete[0].operation_type, WriteOperationType::Sync);
    assert_eq!(events.settled.lock_ignore_poison().len(), 1, "one write-settled");
}

/// New files copy both ways in one run, each reported done, under one terminal
/// event, and every progress frame is the run's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn new_files_copy_both_ways_in_one_run() {
    let rig = Rig::mem_mem().await;
    rig.file(Left, "a.txt", b"left a").await;
    rig.file(Left, "docs/deep/c.txt", b"left c").await;
    rig.file(Right, "b.txt", b"right b").await;
    let steps = vec![
        rig.copy(Left, "a.txt", false).await,
        rig.copy(Left, "docs/deep/c.txt", false).await,
        rig.copy(Right, "b.txt", false).await,
    ];

    let (events, _) = rig.run(steps).await;

    completed_once(&events);
    assert_eq!(rig.read(Right, "a.txt").await.as_deref(), Some(&b"left a"[..]));
    assert_eq!(
        rig.read(Right, "docs/deep/c.txt").await.as_deref(),
        Some(&b"left c"[..])
    );
    assert_eq!(rig.read(Left, "b.txt").await.as_deref(), Some(&b"right b"[..]));
    done(&events, &rig.path(Left, "a.txt"));
    done(&events, &rig.path(Left, "docs/deep/c.txt"));
    done(&events, &rig.path(Right, "b.txt"));
    let progress = events.progress.lock_ignore_poison();
    assert!(!progress.is_empty());
    assert!(progress.iter().all(|p| p.operation_type == WriteOperationType::Sync));
    assert!(
        progress.iter().all(|p| p.files_done <= p.files_total),
        "done never passes the total"
    );
}

/// An empty plan completes at once, with nothing done.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_empty_plan_completes_with_nothing_done() {
    let rig = Rig::mem_mem().await;
    let (events, started) = rig.run(Vec::new()).await;
    completed_once(&events);
    assert_eq!(events.complete.lock_ignore_poison()[0].files_processed, 0);
    assert!(started.part_operation_ids.is_empty());
    assert!(verdicts(&events).is_empty());
}

/// Something appeared where the plan saw nothing: an overwriting copy still
/// leaves it alone, because only "nothing" was agreed to.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_absent_expectation_skips_a_clash_even_when_overwriting() {
    let rig = Rig::mem_mem().await;
    rig.file(Left, "x.txt", b"left").await;
    let step = rig.copy(Left, "x.txt", true).await;
    assert!(matches!(
        &step,
        SyncStep::Copy {
            target: TargetExpectation::Absent,
            ..
        }
    ));
    rig.file(Right, "x.txt", b"appeared since review").await;

    let (events, _) = rig.run(vec![step]).await;

    completed_once(&events);
    assert_eq!(
        rig.read(Right, "x.txt").await.as_deref(),
        Some(&b"appeared since review"[..])
    );
    skipped(&events, &rig.path(Left, "x.txt"), SkipReason::TargetChanged);
    assert_eq!(events.complete.lock_ignore_poison()[0].files_skipped, 1);
}

/// The file an overwrite would replace changed since review: it stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_target_file_is_not_overwritten() {
    let rig = Rig::mem_mem().await;
    rig.file(Left, "x.txt", b"newer left").await;
    rig.file(Right, "x.txt", b"old").await;
    let step = rig.copy(Left, "x.txt", true).await;
    rig.file(Right, "x.txt", b"edited on the right since review").await;

    let (events, _) = rig.run(vec![step]).await;

    completed_once(&events);
    assert_eq!(
        rig.read(Right, "x.txt").await.as_deref(),
        Some(&b"edited on the right since review"[..])
    );
    skipped(&events, &rig.path(Left, "x.txt"), SkipReason::TargetChanged);
}

/// The file an overwrite replaces is still what was reviewed: it's replaced.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_matching_target_file_is_overwritten() {
    let rig = Rig::mem_mem().await;
    rig.file(Left, "x.txt", b"newer left").await;
    rig.file(Right, "x.txt", b"old").await;
    let step = rig.copy(Left, "x.txt", true).await;

    let (events, _) = rig.run(vec![step]).await;

    completed_once(&events);
    assert_eq!(rig.read(Right, "x.txt").await.as_deref(), Some(&b"newer left"[..]));
    done(&events, &rig.path(Left, "x.txt"));
}

/// A source changed between the plan and the run: that item is skipped as
/// drift, and the rest of the run goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_source_that_changed_since_review_is_skipped_and_the_rest_runs() {
    let rig = Rig::mem_mem().await;
    rig.file(Left, "a.txt", b"reviewed").await;
    rig.file(Left, "b.txt", b"b").await;
    rig.file(Left, "gone.txt", b"g").await;
    let steps = vec![
        rig.copy(Left, "a.txt", false).await,
        rig.copy(Left, "b.txt", false).await,
        rig.copy(Left, "gone.txt", false).await,
    ];
    rig.file(Left, "a.txt", b"rewritten after review").await;
    rig.left.delete(&rig.path(Left, "gone.txt")).await.expect("gone");

    let (events, _) = rig.run(steps).await;

    completed_once(&events);
    assert_eq!(rig.read(Right, "a.txt").await, None, "the changed source isn't copied");
    assert_eq!(rig.read(Right, "b.txt").await.as_deref(), Some(&b"b"[..]));
    skipped(&events, &rig.path(Left, "a.txt"), SkipReason::Drift);
    skipped(&events, &rig.path(Left, "gone.txt"), SkipReason::Drift);
    let gone_event = events
        .source_items_done
        .lock_ignore_poison()
        .iter()
        .find(|e| e.source_path.ends_with("gone.txt"))
        .cloned()
        .expect("reported");
    assert!(gone_event.source_removed, "a source that left reads as gone");
    done(&events, &rig.path(Left, "b.txt"));
}

/// A type replacement, folder to file: the plan lists the copy FIRST, and the
/// run still deletes the folder before it copies the file into its place.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_is_replaced_by_a_file_deletes_first() {
    let rig = Rig::mem_mem().await;
    rig.file(Left, "x", b"a file now").await;
    rig.file(Right, "x/inner.txt", b"inside the old folder").await;
    let delete = rig.delete(Right, "x", SyncDeleteHow::Permanent).await;
    assert_eq!(rig.expect(Right, "x").await, TargetExpectation::Directory);
    let copy = SyncStep::Copy {
        from: Left,
        rel_path: "x".into(),
        overwrite: false,
        source: rig.fingerprint(Left, "x").await,
        // What the delete leaves.
        target: TargetExpectation::Absent,
        size_hint: None,
    };

    let (events, started) = rig.run(vec![copy, delete]).await;

    completed_once(&events);
    assert_eq!(rig.read(Right, "x").await.as_deref(), Some(&b"a file now"[..]));
    done(&events, &rig.path(Right, "x"));
    done(&events, &rig.path(Left, "x"));
    assert_eq!(started.part_operation_ids.len(), 2, "a delete part, then a copy part");
}

/// A type replacement, file to folder.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_is_replaced_by_a_folder() {
    let rig = Rig::mem_mem().await;
    rig.file(Left, "y/z.txt", b"in the new folder").await;
    rig.file(Right, "y", b"an old file").await;
    let steps = vec![
        SyncStep::Copy {
            from: Left,
            rel_path: "y".into(),
            overwrite: false,
            source: rig.fingerprint(Left, "y").await,
            target: TargetExpectation::Absent,
            size_hint: None,
        },
        rig.delete(Right, "y", SyncDeleteHow::Permanent).await,
    ];

    let (events, _) = rig.run(steps).await;

    completed_once(&events);
    assert_eq!(rig.expect(Right, "y").await, TargetExpectation::Directory);
    assert_eq!(
        rig.read(Right, "y/z.txt").await.as_deref(),
        Some(&b"in the new folder"[..])
    );
}

/// A type replacement whose delete is held back (the folder changed into a
/// file since review) holds back its copy too: the copy expected the empty
/// place the delete would have left.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_back_delete_holds_back_its_replacement() {
    let rig = Rig::mem_mem().await;
    rig.file(Left, "x", b"left file").await;
    rig.file(Right, "x/inner.txt", b"folder").await;
    let delete = rig.delete(Right, "x", SyncDeleteHow::Permanent).await;
    let copy = SyncStep::Copy {
        from: Left,
        rel_path: "x".into(),
        overwrite: false,
        source: rig.fingerprint(Left, "x").await,
        target: TargetExpectation::Absent,
        size_hint: None,
    };
    rig.right
        .delete(&rig.path(Right, "x/inner.txt"))
        .await
        .expect("emptied");
    rig.right.delete(&rig.path(Right, "x")).await.expect("removed");
    rig.file(Right, "x", b"someone put a file here").await;

    let (events, _) = rig.run(vec![delete, copy]).await;

    completed_once(&events);
    assert_eq!(
        rig.read(Right, "x").await.as_deref(),
        Some(&b"someone put a file here"[..])
    );
    skipped(&events, &rig.path(Right, "x"), SkipReason::TargetChanged);
    skipped(&events, &rig.path(Left, "x"), SkipReason::TargetChanged);
}

/// A permanent delete takes the item; a set-aside moves it into the run's
/// folder on the same volume, keeping its place under it; a delete of an item
/// that changed since review leaves it; one already gone is done.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deletes_go_permanently_or_aside_and_hold_to_what_was_reviewed() {
    let rig = Rig::mem_mem().await;
    rig.file(Right, "old.txt", b"old").await;
    rig.file(Right, "kept/deep.txt", b"keep me aside").await;
    rig.file(Right, "changed.txt", b"abc").await;
    rig.file(Right, "already.txt", b"a").await;
    let aside = SyncDeleteHow::MoveAside {
        folder_rel_path: ".cmdr-sync/deleted/2026-12-05 120000".into(),
    };
    let steps = vec![
        rig.delete(Right, "old.txt", SyncDeleteHow::Permanent).await,
        rig.delete(Right, "kept/deep.txt", aside).await,
        rig.delete(Right, "changed.txt", SyncDeleteHow::Permanent).await,
        rig.delete(Right, "already.txt", SyncDeleteHow::Permanent).await,
    ];
    rig.file(Right, "changed.txt", b"abcdef, edited since").await;
    rig.right.delete(&rig.path(Right, "already.txt")).await.expect("gone");

    let (events, started) = rig.run(steps).await;

    completed_once(&events);
    assert_eq!(rig.read(Right, "old.txt").await, None);
    assert_eq!(rig.read(Right, "kept/deep.txt").await, None, "set aside");
    assert_eq!(
        rig.read(Right, ".cmdr-sync/deleted/2026-12-05 120000/kept/deep.txt")
            .await
            .as_deref(),
        Some(&b"keep me aside"[..]),
        "kept under its own place in the run's folder"
    );
    assert_eq!(
        rig.read(Right, "changed.txt").await.as_deref(),
        Some(&b"abcdef, edited since"[..])
    );
    done(&events, &rig.path(Right, "old.txt"));
    done(&events, &rig.path(Right, "kept/deep.txt"));
    done(&events, &rig.path(Right, "already.txt"));
    skipped(&events, &rig.path(Right, "changed.txt"), SkipReason::TargetChanged);

    // Each kind journals as the operation it is: the set-aside is a Move, which
    // an undo puts back; the permanent delete isn't undoable.
    let conn = open_read_connection(rig.log.db()).expect("journal");
    let rows: Vec<_> = started
        .part_operation_ids
        .iter()
        .map(|id| read_operation(&conn, id).expect("read").expect("a journaled part"))
        .collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].kind, OpKind::Delete);
    assert_eq!(rows[0].rollback_state, RollbackState::NotRollbackable);
    assert_eq!(rows[1].kind, OpKind::Move);
    assert_eq!(rows[1].rollback_state, RollbackState::Rollbackable);
}

/// A trash step on a side with no trash refuses the whole run before anything
/// is queued: the plan picks permanent or set-aside there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_trash_where_there_is_none_refuses_the_run() {
    let rig = Rig::mem_mem().await;
    rig.file(Right, "old.txt", b"old").await;
    let step = rig.delete(Right, "old.txt", SyncDeleteHow::Trash).await;
    let refused = rig
        .engine
        .start_sync(
            Arc::new(CollectorEventSink::new()),
            rig.plan(vec![step]),
            Initiator::User,
        )
        .await;
    assert!(
        matches!(refused, Err(WriteOperationError::TrashNotSupported { .. })),
        "{refused:?}"
    );
    assert!(rig.read(Right, "old.txt").await.is_some());
}

/// The OS trash, for real, on the local disk (macOS: the test holds
/// `TrashCleanup` over what it trashes).
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_trash_step_takes_the_item_to_the_trash_and_is_undoable() {
    let rig = Rig::local_mem().await;
    rig.file(Left, "trash me.txt", b"t").await;
    let native = rig.native(Left, "trash me.txt");
    let _cleanup = crate::testing::TrashCleanup::of(&[&native]);
    if !rig.left.has_trash() {
        return;
    }
    let step = rig.delete(Left, "trash me.txt", SyncDeleteHow::Trash).await;

    let (events, started) = rig.run(vec![step]).await;

    completed_once(&events);
    assert!(!native.exists());
    let conn = open_read_connection(rig.log.db()).expect("journal");
    let row = read_operation(&conn, &started.part_operation_ids[0])
        .expect("read")
        .expect("journaled");
    assert_eq!(row.kind, OpKind::Trash);
    assert_eq!(row.rollback_state, RollbackState::Rollbackable);
}

/// Undo eligibility per part: new copies stay undoable even when the same run
/// overwrote a file, because overwriting copies journal as a part of their own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn new_copies_stay_undoable_beside_an_overwrite() {
    let rig = Rig::mem_mem().await;
    rig.file(Left, "new.txt", b"new").await;
    rig.file(Left, "both.txt", b"newer").await;
    rig.file(Right, "both.txt", b"older").await;
    let steps = vec![
        rig.copy(Left, "new.txt", false).await,
        rig.copy(Left, "both.txt", true).await,
    ];

    let (events, started) = rig.run(steps).await;

    completed_once(&events);
    let conn = open_read_connection(rig.log.db()).expect("journal");
    let rows: Vec<_> = started
        .part_operation_ids
        .iter()
        .map(|id| read_operation(&conn, id).expect("read").expect("a journaled part"))
        .collect();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.kind == OpKind::Copy));
    assert_eq!(rows[0].rollback_state, RollbackState::Rollbackable, "the new copy");
    assert_eq!(rows[1].rollback_state, RollbackState::NotRollbackable, "the overwrite");
    assert_eq!(rows[0].source_volume_id.as_deref(), Some("left"));
    assert_eq!(rows[0].dest_volume_id.as_deref(), Some("right"));
}

/// The local disk on one side and an in-memory volume on the other: copies
/// both ways and a delete on each kind.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_spans_two_volume_kinds() {
    let rig = Rig::local_mem().await;
    rig.file(Left, "from disk.txt", b"disk").await;
    rig.file(Left, "stale on disk.txt", b"stale").await;
    rig.file(Right, "folder/from memory.txt", b"memory").await;
    rig.file(Right, "stale in memory.txt", b"stale").await;
    let steps = vec![
        rig.copy(Left, "from disk.txt", false).await,
        rig.copy(Right, "folder/from memory.txt", false).await,
        rig.delete(Left, "stale on disk.txt", SyncDeleteHow::Permanent).await,
        rig.delete(Right, "stale in memory.txt", SyncDeleteHow::Permanent).await,
    ];

    let (events, _) = rig.run(steps).await;

    completed_once(&events);
    assert_eq!(rig.read(Right, "from disk.txt").await.as_deref(), Some(&b"disk"[..]));
    assert_eq!(
        rig.read(Left, "folder/from memory.txt").await.as_deref(),
        Some(&b"memory"[..])
    );
    assert_eq!(rig.read(Left, "stale on disk.txt").await, None);
    assert_eq!(rig.read(Right, "stale in memory.txt").await, None);
    assert_eq!(
        verdicts(&events)
            .iter()
            .filter(|(_, outcome, _)| *outcome == SourceItemOutcome::Done)
            .count(),
        4
    );
}

/// The refusals before anything is queued: a step reaching outside its root, a
/// side that takes no writes, and a root a route serves.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_start_refuses_unsafe_runs_whole() {
    let rig = Rig::mem_mem().await;
    rig.file(Left, "a.txt", b"a").await;
    let escaping = SyncStep::Delete {
        side: Right,
        rel_path: "../outside".into(),
        how: SyncDeleteHow::Permanent,
        target: TargetExpectation::Directory,
        size_hint: None,
    };
    let refused = rig
        .engine
        .start_sync(
            Arc::new(CollectorEventSink::new()),
            rig.plan(vec![escaping]),
            Initiator::User,
        )
        .await;
    assert!(
        matches!(refused, Err(WriteOperationError::InvalidName { .. })),
        "{refused:?}"
    );
    let root_itself = SyncStep::Delete {
        side: Right,
        rel_path: String::new(),
        how: SyncDeleteHow::Permanent,
        target: TargetExpectation::Directory,
        size_hint: None,
    };
    let refused = rig
        .engine
        .start_sync(
            Arc::new(CollectorEventSink::new()),
            rig.plan(vec![root_itself]),
            Initiator::User,
        )
        .await;
    assert!(
        matches!(refused, Err(WriteOperationError::InvalidName { .. })),
        "{refused:?}"
    );

    let read_only = Rig::with(
        in_memory("Left"),
        in_memory("Right").with_write_access_under(
            "/R",
            cmdr_fs::volume::WriteAccess::Unwritable {
                reason: cmdr_fs::volume::UnwritableReason::ReadOnlyFilesystem,
            },
        ),
    )
    .await;
    read_only.file(Left, "a.txt", b"a").await;
    let step = read_only.copy(Left, "a.txt", false).await;
    let refused = read_only
        .engine
        .start_sync(
            Arc::new(CollectorEventSink::new()),
            read_only.plan(vec![step]),
            Initiator::User,
        )
        .await;
    assert!(
        matches!(refused, Err(WriteOperationError::DestinationNotWritable { .. })),
        "{refused:?}"
    );

    let routed = Rig::mem_mem().await;
    routed.file(Left, "a.txt", b"a").await;
    let step = routed.copy(Left, "a.txt", false).await;
    // Every path under `/` reads as inside a zip, as `/R` would inside `/x.zip`.
    routed.engine.volumes().route(
        cmdr_fs::app_path::AppPath::from_normalized("/").expect("the root"),
        cmdr_fs::volume::RoutedKind::Archive,
        Arc::new(in_memory("Zip")),
    );
    let refused = routed
        .engine
        .start_sync(
            Arc::new(CollectorEventSink::new()),
            routed.plan(vec![step]),
            Initiator::User,
        )
        .await;
    assert!(
        matches!(refused, Err(WriteOperationError::ReadOnlyDevice { .. })),
        "{refused:?}"
    );
    assert_eq!(routed.read(Right, "a.txt").await, None);
}
