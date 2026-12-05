//! End to end on real volumes: walk, classify, plan, review, start, and the write
//! engine's run, then the files as they landed.

use std::sync::Arc;
use std::time::Duration;

use cmdr_fs::volume::Volume as _;
use cmdr_operation_log::types::Initiator;
use cmdr_operations::testing::CollectorEventSink;
use cmdr_sync::model::{PlanAction, SyncMode};

use super::error::SyncError;
use super::session::SyncSessions;
use super::test_support::{Disk, opened, options, store};
use super::wire::SyncStartedAnswer;
use crate::ignore_poison::IgnorePoison;
use crate::settings::{NoTrashTarget, SyncSettings};
use crate::test_support::wait_until_async;

async fn run(
    sessions: &SyncSessions,
    id: &str,
    settings: SyncSettings,
) -> (Result<SyncStartedAnswer, SyncError>, Arc<CollectorEventSink>) {
    let events = Arc::new(CollectorEventSink::new());
    let started = sessions
        .start(
            id,
            settings,
            crate::operations_host::app_engine(),
            Arc::clone(&events) as Arc<dyn cmdr_operations::OperationEventSink>,
            Initiator::User,
            100,
        )
        .await;
    if started.is_ok() {
        wait_until_async(Duration::from_secs(20), "the run to settle", || {
            !events.settled.lock_ignore_poison().is_empty()
        })
        .await;
    }
    (started, events)
}

/// left: /L/{docs/a.txt newer, docs/new.txt, photos/{p1,p2}}; right: /R/{docs/a.txt older, stale.txt, old/{x}}
async fn mirror_pair(tag: &str) -> (Disk, Disk) {
    let (left, right) = (Disk::new(&format!("{tag}-left")), Disk::new(&format!("{tag}-right")));
    left.file("/L/docs/a.txt", b"fresh", 2_000).await;
    left.file("/L/docs/new.txt", b"new", 100).await;
    left.file("/L/photos/p1", b"one", 100).await;
    left.file("/L/photos/p2", b"two", 100).await;
    left.file("/L/keep.txt", b"k", 100).await;
    right.file("/R/docs/a.txt", b"stale", 1_000).await;
    right.file("/R/keep.txt", b"k", 100).await;
    right.file("/R/stale.txt", b"s", 100).await;
    right.file("/R/old/x", b"x", 100).await;
    (left, right)
}

/// Lets the mirror past the 50 % limit: four of eight right entries go.
fn roomy() -> SyncSettings {
    SyncSettings {
        max_removal_percent: 100,
        ..SyncSettings::default()
    }
}

#[tokio::test]
async fn a_mirror_makes_the_right_a_copy_of_the_left() {
    let (left, right) = mirror_pair("mirror").await;
    let sessions = store();
    let (id, ready) = opened(
        &sessions,
        left.at("/L"),
        right.at("/R"),
        SyncMode::MirrorRight,
        options(),
    )
    .await;
    ready.expect("ready");

    let (started, events) = run(&sessions, &id, roomy()).await;
    let started = started.expect("the run starts");
    assert_eq!(started.changed_since_comparison, 0);
    assert!(
        events.errors.lock_ignore_poison().is_empty(),
        "{:?}",
        events.errors.lock_ignore_poison()
    );

    assert_eq!(right.read("/R/docs/a.txt").await.as_deref(), Some(&b"fresh"[..]));
    assert_eq!(right.read("/R/docs/new.txt").await.as_deref(), Some(&b"new"[..]));
    assert_eq!(right.read("/R/photos/p2").await.as_deref(), Some(&b"two"[..]));
    assert!(!right.has("/R/stale.txt").await);
    assert!(!right.has("/R/old").await);
    assert_eq!(
        left.read("/L/docs/a.txt").await.as_deref(),
        Some(&b"fresh"[..]),
        "the left is untouched"
    );
}

#[tokio::test]
async fn kept_deletes_move_into_the_dated_folder() {
    let (left, right) = mirror_pair("aside").await;
    let sessions = store();
    let (id, ready) = opened(
        &sessions,
        left.at("/L"),
        right.at("/R"),
        SyncMode::MirrorRight,
        options(),
    )
    .await;
    ready.expect("ready");
    let keep = SyncSettings {
        no_trash_target: NoTrashTarget::KeepInDatedFolder,
        ..roomy()
    };
    let (started, _) = run(&sessions, &id, keep).await;
    started.expect("the run starts");

    assert!(!right.has("/R/stale.txt").await);
    let deleted = right
        .volume
        .list_directory_with_cancel(&super::test_support::app("/R/.cmdr-sync/deleted"), None, None)
        .await
        .expect("the set-aside folder");
    assert_eq!(deleted.len(), 1, "one dated folder per run");
    let dated = &deleted[0].name;
    assert_eq!(
        right
            .read(&format!("/R/.cmdr-sync/deleted/{dated}/stale.txt"))
            .await
            .as_deref(),
        Some(&b"s"[..])
    );
    assert!(right.has(&format!("/R/.cmdr-sync/deleted/{dated}/old/x")).await);
}

#[tokio::test]
async fn a_skipped_row_stays_as_it_was() {
    let (left, right) = mirror_pair("skip").await;
    let sessions = store();
    let (id, ready) = opened(
        &sessions,
        left.at("/L"),
        right.at("/R"),
        SyncMode::MirrorRight,
        options(),
    )
    .await;
    ready.expect("ready");
    let stale = sessions
        .rows(&id, 0, 50)
        .expect("rows")
        .rows
        .into_iter()
        .find(|r| r.name == "stale.txt")
        .expect("a row")
        .item_id;
    sessions.set_action(&id, stale, Some(PlanAction::Skip)).expect("a skip");
    let (started, _) = run(&sessions, &id, roomy()).await;
    started.expect("the run starts");
    assert!(right.has("/R/stale.txt").await, "the person kept it");
    assert!(!right.has("/R/old").await);
}

#[tokio::test]
async fn a_target_edited_after_the_comparison_is_skipped_not_overwritten() {
    let (left, right) = mirror_pair("target-edit").await;
    let sessions = store();
    let (id, ready) = opened(
        &sessions,
        left.at("/L"),
        right.at("/R"),
        SyncMode::MirrorRight,
        options(),
    )
    .await;
    ready.expect("ready");
    right
        .volume
        .replace_file_from_outside(&super::test_support::app("/R/docs/a.txt"), b"edited!".to_vec(), 3_000);

    let (started, _) = run(&sessions, &id, roomy()).await;
    started.expect("the run starts");
    assert_eq!(right.read("/R/docs/a.txt").await.as_deref(), Some(&b"edited!"[..]));
    assert_eq!(
        right.read("/R/docs/new.txt").await.as_deref(),
        Some(&b"new"[..]),
        "the rest ran"
    );
}

#[tokio::test]
async fn a_plan_with_nothing_to_do_doesn_t_start() {
    let (left, right) = (Disk::new("same-left"), Disk::new("same-right"));
    left.file("/L/a", b"a", 1).await;
    right.file("/R/a", b"a", 1).await;
    let sessions = store();
    let (id, ready) = opened(
        &sessions,
        left.at("/L"),
        right.at("/R"),
        SyncMode::MirrorRight,
        options(),
    )
    .await;
    ready.expect("ready");
    let (started, _) = run(&sessions, &id, roomy()).await;
    assert!(matches!(started, Err(SyncError::NothingToDo)));
}

#[tokio::test]
async fn a_local_source_changed_since_the_comparison_is_left_out() {
    let dir = crate::test_support::TestDir::new("sync-run-local");
    std::fs::create_dir_all(dir.join("L")).expect("a folder");
    std::fs::write(dir.join("L/a.txt"), b"reviewed").expect("a file");
    std::fs::write(dir.join("L/b.txt"), b"b").expect("a file");
    let local_id = format!("sync-test-local-{}", uuid::Uuid::new_v4());
    let local = cmdr_local::LocalPosixVolume::local_folder("Disk", "/", cmdr_fs::volume::host::VolumeHost::detached());
    crate::file_system::volume::manager::get_volume_manager().register(&local_id, Arc::new(local));
    let right = Disk::new("local-right");
    right.dir("/R").await;

    let sessions = store();
    let left_root = crate::test_support::native_app_path(dir.join("L"));
    let left_at = cmdr_sync::profiles::SyncLocation {
        volume_id: local_id.clone(),
        path: left_root.as_str().to_string(),
    };
    let (id, ready) = opened(&sessions, left_at, right.at("/R"), SyncMode::UpdateRight, options()).await;
    ready.expect("ready");
    std::fs::write(dir.join("L/a.txt"), b"edited since").expect("an edit");

    let (started, _) = run(&sessions, &id, roomy()).await;
    let started = started.expect("the run starts");
    assert_eq!(started.changed_since_comparison, 1);
    assert_eq!(right.read("/R/b.txt").await.as_deref(), Some(&b"b"[..]));
    assert!(!right.has("/R/a.txt").await, "a source nobody reviewed isn't copied");
    crate::file_system::volume::manager::get_volume_manager().unregister(&local_id);
}
