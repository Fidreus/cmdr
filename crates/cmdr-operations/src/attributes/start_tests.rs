//! A Change attributes operation's start and controls: what it refuses before it queues, and
//! what a cancel and a pause do mid-walk.

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::metadata::{AttributeModelAnswer, AttributesUnavailable, BitChange};
use cmdr_fs::testing::test_volume_id;
use cmdr_fs::volume::Volume;

use super::AttributesInside::Files;
use super::test_support::*;
use crate::types::WriteOperationError;

/// A selection where nothing can change refuses the whole start, typed, before anything is
/// queued or read.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_selection_where_nothing_can_change_refuses_the_start() {
    let store = store().with_attribute_model_under(
        "/stick",
        AttributeModelAnswer::Unavailable(AttributesUnavailable::NoPermissionsOnThisFilesystem),
    );
    let rig = Rig::over(store, |volume| volume);
    rig.store.create_directory(&app("/stick")).await.expect("a folder");
    rig.file_as_made("/stick/a.txt").await;
    let made = rig.mode("/stick/a.txt").await;

    let refused = rig
        .start(&["/stick/a.txt"], config(mode_change(0o020, BitChange::On), None))
        .await
        .err();

    assert!(
        matches!(
            refused,
            Some(WriteOperationError::AttributesUnavailable {
                reason: AttributesUnavailable::NoPermissionsOnThisFilesystem,
                ..
            })
        ),
        "{refused:?}"
    );
    assert_eq!(rig.mode("/stick/a.txt").await, made);
}

/// A selection mixing items that can change with one where nothing can runs: the others
/// change, and the one that can't stays as it is, counted `unavailable`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_item_where_nothing_can_change_beside_others_is_a_counted_skip() {
    let store = store().with_attribute_model_under(
        "/stick",
        AttributeModelAnswer::Unavailable(AttributesUnavailable::NoPermissionsOnThisFilesystem),
    );
    let rig = Rig::over(store, |volume| volume);
    rig.store.create_directory(&app("/stick")).await.expect("a folder");
    rig.file_as_made("/stick/a.txt").await;
    let made = rig.mode("/stick/a.txt").await;
    rig.file("/b.txt", 0o644).await;

    let ran = rig
        .run(
            &["/stick/a.txt", "/b.txt"],
            config(mode_change(0o020, BitChange::On), None),
        )
        .await;

    let complete = ran.complete();
    assert_eq!(complete.attribute_skips.map(|skips| skips.unavailable), Some(1));
    assert_eq!(rig.mode("/stick/a.txt").await, made, "left as it was");
    assert_eq!(rig.mode("/b.txt").await, 0o664);
    assert_eq!(rig.mode_rows(&ran.id).len(), 1, "only the changed item is journaled");
}

/// An unregistered volume refuses as every start does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unregistered_volume_refuses_the_start() {
    let rig = Rig::new();

    let refused = rig
        .engine
        .start_change_attributes(
            std::sync::Arc::new(crate::event_sinks::CollectorEventSink::new()) as _,
            test_volume_id("not-registered"),
            vec![app("/a.txt")],
            config(mode_change(0o020, BitChange::On), None),
            cmdr_operation_log::types::Initiator::User,
        )
        .await;

    assert!(refused.is_err());
}

/// `/t` (755) with five files (644).
async fn five_files(rig: &Rig) {
    rig.dir("/t", 0o755).await;
    for n in 1..=5 {
        rig.file(&format!("/t/{n}.txt"), 0o644).await;
    }
}

/// A cancel mid-walk stops before the next item and keeps what changed; the journal holds
/// exactly the changed items, and the undo puts them back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancel_keeps_what_changed_and_the_undo_puts_it_back() {
    let rig = Rig::new();
    five_files(&rig).await;
    rig.volume.hold_write(3);

    let (events, id) = rig
        .start(&["/t"], config(mode_change(0o020, BitChange::On), Some(Files)))
        .await
        .expect("starts");
    rig.volume.write_held().await;
    rig.engine.cancel_operation(&id);
    rig.volume.release();
    settled(&events).await;

    assert_eq!(events.cancelled.lock_ignore_poison().len(), 1);
    assert!(events.complete.lock_ignore_poison().is_empty());
    let changed = rig.mode_rows(&id);
    assert_eq!(
        changed.len(),
        3,
        "the two before the hold and the held one: {changed:?}"
    );
    assert_eq!(rig.mode("/t/4.txt").await, 0o644, "nothing after the cancel");
    assert_eq!(
        rig.mode("/t").await,
        0o755,
        "the folder, written after its files, wasn't reached"
    );

    let undo = rig.undo(&id).await;

    assert_eq!((undo.restored, undo.skipped), (3, 0), "{undo:?}");
    for n in 1..=5 {
        assert_eq!(rig.mode(&format!("/t/{n}.txt")).await, 0o644);
    }
}

/// A pause parks the walk at its next item; a resume carries on to the end.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pause_parks_the_walk_until_resumed() {
    let rig = Rig::new();
    five_files(&rig).await;
    rig.volume.hold_write(2);

    let (events, id) = rig
        .start(&["/t"], config(mode_change(0o020, BitChange::On), Some(Files)))
        .await
        .expect("starts");
    rig.volume.write_held().await;
    rig.engine.pause_operation(&id);
    rig.volume.release();
    // The walk parks at its next boundary: no third write comes, however long it's given.
    let ran_on = tokio::time::timeout(std::time::Duration::from_millis(300), async {
        while rig.volume.writes() < 3 {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(ran_on.is_err(), "parked: no write after the pause");
    assert!(events.settled.lock_ignore_poison().is_empty());

    rig.engine.resume_operation(&id);
    settled(&events).await;

    assert_eq!(events.complete.lock_ignore_poison().len(), 1);
    assert_eq!(rig.mode_rows(&id).len(), 6);
}
