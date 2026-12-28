//! A run that deletes on a phone, which answers a stat from a listing it may have remembered for a few
//! seconds: each file is asked about by its number right before it goes, with nothing in between.

use std::sync::Arc;

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::testing::test_volume_id;
use cmdr_fs::volume::Volume;
use cmdr_operation_log::types::SkipReason;

use super::SyncDeleteHow::Permanent;
use super::SyncSide::{Left, Right};
use super::test_support::{Rig, in_memory, in_replacement, verdict_for};
use crate::remembering_phone_test_support::{Asked, RememberingPhone};
use crate::types::SourceItemOutcome;

/// A disk on the left, a phone on the right.
async fn with_a_phone() -> (Rig, Arc<RememberingPhone>) {
    let mut rig = Rig::mem_mem().await;
    let phone = RememberingPhone::over(Arc::new(in_memory("Phone")));
    rig.right = Arc::clone(&phone) as Arc<dyn Volume>;
    rig.engine
        .volumes()
        .register(&test_volume_id("right"), Arc::clone(&rig.right));
    rig.mkdir(Right, "").await;
    (rig, phone)
}

/// The files it was asked to delete, each asked about right before.
fn deleted_on_a_look(asked: &[Asked]) -> Vec<AppPathBuf> {
    let mut deleted = Vec::new();
    for (at, request) in asked.iter().enumerate() {
        if let Asked::Delete(path) = request {
            let before = at.checked_sub(1).map(|before| &asked[before]);
            assert_eq!(before, Some(&Asked::Look(path.clone())), "{asked:?}");
            deleted.push(path.clone());
        }
    }
    deleted
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_saved_on_the_phone_a_moment_ago_isnt_deleted() {
    let (rig, phone) = with_a_phone().await;
    rig.file(Right, "old.txt", b"old!").await;
    rig.file(Right, "saved.txt", b"old!").await;
    let steps = vec![
        rig.delete(Right, "saved.txt", Permanent).await,
        rig.delete(Right, "old.txt", Permanent).await,
    ];
    phone.remember(&rig.right_root).await;
    let saved = rig.path(Right, "saved.txt");
    phone.inner.replace_file_from_outside(&saved, b"new!".to_vec(), 5);

    let (events, _) = rig.run(steps).await;

    assert_eq!(rig.read(Right, "saved.txt").await.as_deref(), Some(&b"new!"[..]));
    assert_eq!(
        verdict_for(&events, &saved),
        Some((SourceItemOutcome::Skipped, Some(SkipReason::TargetChanged)))
    );
    assert_eq!(rig.read(Right, "old.txt").await, None, "an untouched file goes");
}

/// ❗ A big folder takes a phone many seconds to list, so no listing may come between the look and the delete.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_comes_between_a_files_look_and_its_delete() {
    let (rig, phone) = with_a_phone().await;
    let mut steps = Vec::new();
    for name in ["a.txt", "b.txt", "c.txt"] {
        rig.file(Right, name, b"old!").await;
        steps.push(rig.delete(Right, name, Permanent).await);
    }
    phone.take_asked();

    rig.run(steps).await;

    let files = ["a.txt", "b.txt", "c.txt"].map(|name| rig.path(Right, name));
    assert_eq!(deleted_on_a_look(&phone.take_asked()), files);
}

/// The same for the files of a folder that a file replaced: they're deleted where they were set aside.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_files_of_a_replaced_folder_go_on_a_look_of_their_own() {
    let (rig, phone) = with_a_phone().await;
    rig.file(Left, "photos", b"the new file").await;
    let mut steps = Vec::new();
    for name in ["photos/a.txt", "photos/b.txt"] {
        rig.file(Right, name, b"old!").await;
    }
    for rel in ["photos", "photos/b.txt", "photos/a.txt"] {
        steps.push(in_replacement(rig.delete(Right, rel, Permanent).await, "photos"));
    }
    let mut copy = rig.copy(Left, "photos", false).await;
    if let super::SyncStep::Copy { target, .. } = &mut copy {
        *target = crate::target_binding::TargetExpectation::Absent;
    }
    steps.push(in_replacement(copy, "photos"));
    phone.take_asked();

    rig.run(steps).await;

    assert_eq!(rig.read(Right, "photos").await.as_deref(), Some(&b"the new file"[..]));
    assert_eq!(deleted_on_a_look(&phone.take_asked()).len(), 2);
}
