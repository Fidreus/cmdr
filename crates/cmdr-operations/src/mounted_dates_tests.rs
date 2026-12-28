//! "Move into the archive" for files on a mounted share (#2538): the compress and the delete that
//! names it. The moves between drives have cells of their own beside their engines.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::{TestDir, test_volume_id, wait_until_async};
use cmdr_operation_log::types::Initiator;

use crate::event_sinks::CollectorEventSink;
use crate::mounted_dates::played::PlayedMount;
use crate::mounted_dates::{MountedDates, Settled};
use crate::testing::{TestOperations, app_path_of};
use crate::types::{VolumeCopyConfig, WriteCompleteEvent, WriteOperationConfig};

const VOLUME: &str = "root";

pub(super) async fn completed(events: &CollectorEventSink) -> WriteCompleteEvent {
    wait_until_async(Duration::from_secs(20), "a terminal event", || {
        !events.complete.lock_ignore_poison().is_empty() || !events.errors.lock_ignore_poison().is_empty()
    })
    .await;
    let complete = events.complete.lock_ignore_poison();
    let errors = events.errors.lock_ignore_poison();
    complete
        .first()
        .cloned()
        .unwrap_or_else(|| panic!("must complete: {errors:?}"))
}

/// Compresses `sources` into `archive`, remembering them, and deletes them by that record after
/// `in_between`: what the app runs for "Move into the archive".
pub(super) async fn move_into_a_new_archive(
    engine: &TestOperations,
    sources: &[AppPathBuf],
    archive: &Path,
    in_between: impl FnOnce(),
) -> WriteCompleteEvent {
    let events = Arc::new(CollectorEventSink::new());
    let packed_by = engine
        .start_volume_compress(
            events.clone(),
            test_volume_id(VOLUME),
            sources.to_vec(),
            test_volume_id(VOLUME),
            app_path_of(archive).wire().into_owned(),
            VolumeCopyConfig {
                remember_originals: true,
                ..VolumeCopyConfig::default()
            },
            None,
            Initiator::User,
        )
        .await
        .expect("start the compress")
        .operation_id;
    completed(&events).await;
    in_between();
    let events = Arc::new(CollectorEventSink::new());
    engine
        .delete_files_start(
            events.clone(),
            sources.to_vec(),
            WriteOperationConfig {
                packed_by: Some(packed_by),
                ..WriteOperationConfig::default()
            },
            Some(test_volume_id(VOLUME)),
            Initiator::User,
            None,
        )
        .await
        .expect("start the delete");
    completed(&events).await
}

pub(super) fn engine() -> TestOperations {
    let engine = TestOperations::new();
    let boot = crate::local_disk::folder_volume(
        "Test root",
        cmdr_fs::mount_layout::boot_volume_root(),
        crate::host::testing::pane_order_host(),
    );
    engine.volumes().register(&test_volume_id(VOLUME), boot);
    engine
}

/// The packing opens each file, which used to change the date its original was held to.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn untouched_files_on_a_mounted_share_all_go_into_the_archive() {
    let dir = TestDir::on_system_drive("mounted_dates_untouched");
    let docs = dir.join("docs");
    std::fs::create_dir(&docs).expect("mkdir");
    let mount = PlayedMount::at(&docs);
    let shown = SystemTime::now() - Duration::from_secs(60);
    for name in ["a.txt", "b.txt"] {
        mount.save(&docs.join(name), b"text", shown, shown + Duration::from_millis(40));
    }

    let done = move_into_a_new_archive(&engine(), &[app_path_of(&docs)], &dir.join("out.zip"), || {
        mount.open_all();
    })
    .await;

    assert!(done.appeared_during_move.is_none(), "{:?}", done.appeared_during_move);
    assert!(!docs.exists());
}

/// A save after the compress, of the same length, that the mount doesn't show yet.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_saved_on_a_mounted_share_after_its_compress_stays() {
    let dir = TestDir::on_system_drive("mounted_dates_saved");
    let docs = dir.join("docs");
    std::fs::create_dir(&docs).expect("mkdir");
    let mount = PlayedMount::at(&docs);
    let shown = SystemTime::now() - Duration::from_secs(60);
    let file = docs.join("a.txt");
    mount.save(&file, b"old!", shown, shown);

    let done = move_into_a_new_archive(&engine(), &[app_path_of(&docs)], &dir.join("out.zip"), || {
        mount.save(&file, b"new!", shown, shown + Duration::from_secs(9));
    })
    .await;

    assert_eq!(std::fs::read(&file).expect("it stays"), b"new!");
    assert_eq!(done.appeared_during_move.map(|left| left.changed_count), Some(1));
}

/// What can't be opened may hide a save. Whatever isn't a file is never opened: a pipe would wait
/// for its other end.
#[cfg(unix)]
#[test]
fn only_a_file_on_a_mount_is_opened() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = TestDir::new("mounted_dates_settle");
    let (own, share) = (dir.join("own"), dir.join("share"));
    for folder in [&own, &share] {
        std::fs::create_dir(folder).expect("mkdir");
        std::fs::write(folder.join("a.txt"), b"text").expect("seed");
    }
    let _mount = PlayedMount::at(&share);
    std::os::unix::fs::symlink("a.txt", share.join("link")).expect("link");
    let dates = MountedDates::default();

    assert_eq!(dates.settle(&own.join("a.txt")), Settled::AsShown);
    assert_eq!(dates.settle(&share.join("a.txt")), Settled::Opened);
    assert_eq!(dates.settle(&share.join("link")), Settled::AsShown);
    assert_eq!(dates.settle(&share.join("gone")), Settled::AsShown);
    assert_eq!(dates.settle(&share), Settled::AsShown);

    let locked = std::fs::Permissions::from_mode(0o000);
    std::fs::set_permissions(share.join("a.txt"), locked).expect("chmod");
    // Root opens it all the same.
    if std::fs::File::open(share.join("a.txt")).is_err() {
        assert_eq!(dates.settle(&share.join("a.txt")), Settled::Refused);
    }
}

/// ❗ A zip whose entries are about to go, on a mount: while an app holds it so that it won't open, a
/// save may be hiding, and the edit that drops the entries may well find it open again.
#[cfg(unix)]
#[tokio::test]
async fn a_source_zip_that_wont_open_vouches_for_nothing() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::time::UNIX_EPOCH;

    use cmdr_fs::os_junk_files::OsJunkFiles;

    use crate::packed_originals::{Look, PackedOriginals, ReadFrom, Verdict, judge_source_archive};

    let dir = TestDir::new("mounted_dates_source_zip");
    let zip = dir.join("a.zip");
    std::fs::write(&zip, b"zip").expect("seed");
    let long_ago = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let file = std::fs::File::options().write(true).open(&zip).expect("open");
    file.set_modified(long_ago).expect("date it");
    let _mount = PlayedMount::at(&dir);
    let volume = crate::local_disk::folder_volume("Share", dir.to_path_buf(), crate::host::testing::pane_order_host());
    let path = app_path_of(&zip);
    let look = Look::of_local(&zip).expect("a look");
    let packed = PackedOriginals::of(
        &*volume,
        OsJunkFiles::Include,
        ReadFrom::at(SystemTime::now()),
        Some((path.clone(), Some(look))),
        std::iter::empty(),
    );
    let engine = TestOperations::new();
    let state = engine.new_operation_state(Duration::ZERO);
    assert_eq!(
        judge_source_archive(&state, &*volume, &packed, &path).await,
        Verdict::Unchanged,
        "precondition"
    );

    // Its change time moves too, which alone would read as `Changed`.
    let mode = |mode| std::fs::set_permissions(&zip, std::fs::Permissions::from_mode(mode)).expect("chmod");
    mode(0o000);
    // Root opens it all the same.
    if std::fs::File::open(&zip).is_err() {
        assert_eq!(
            judge_source_archive(&state, &*volume, &packed, &path).await,
            Verdict::Unproven
        );
    }
    mode(0o600);
}

/// ❗ A server that went silent answers an open late or never. A Cancel doesn't wait for it, and what
/// wasn't looked at isn't vouched for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancel_ends_a_look_at_a_file_that_wont_open() {
    use crate::packed_originals::{
        PackedOriginal, PackedOriginals, ReadFrom, Verdict, judge_file, look_at_planned_file,
    };

    let dir = TestDir::new("mounted_dates_cancel");
    let file = dir.join("a.txt");
    std::fs::write(&file, b"text").expect("seed");
    let mount = PlayedMount::at(&dir);
    let volume = crate::local_disk::folder_volume("Share", dir.to_path_buf(), crate::host::testing::pane_order_host());
    let path = app_path_of(&file);
    let row = volume.get_metadata(&path).await.expect("a row");
    let engine = TestOperations::new();
    let mut state = engine.new_operation_state(Duration::ZERO);
    state.remembers_originals = true;
    let look = look_at_planned_file(&state, &*volume, &path, &row)
        .await
        .expect("a look");
    let original = PackedOriginal {
        path: &path,
        is_directory: false,
        size: 4,
        modified: None,
        look: Some(&look),
    };
    let packed = PackedOriginals::of(
        &*volume,
        cmdr_fs::os_junk_files::OsJunkFiles::Include,
        ReadFrom::at(SystemTime::now() + Duration::from_secs(60)),
        None,
        [(original, None)].into_iter(),
    );
    assert_eq!(
        judge_file(&state, &*volume, &packed, &path, &row).await,
        Verdict::Unchanged,
        "precondition"
    );

    let (release, held) = std::sync::mpsc::channel::<()>();
    let stop = state.stop_work.clone();
    mount.hold_the_open_of(&file, move || {
        stop.cancel();
        let _ = held.recv_timeout(Duration::from_secs(20));
    });
    let looks = judge_file(&state, &*volume, &packed, &path, &row);
    let verdict = tokio::time::timeout(Duration::from_secs(5), looks).await;
    let _ = release.send(());
    assert_eq!(verdict.expect("the Cancel doesn't wait"), Verdict::Unproven);
}
