//! A copy of only some files (#707) that carries on past a failure (`carry_on.rs`): a file the filter
//! leaves out was never part of the copy, so it's never read, never on the list of what failed, and in no
//! count but its own. On the disk and between volumes.
//!
//! The filter is `*.txt` throughout, and what it leaves out ends in `.tmp`.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cmdr_fs::app_path::{AppPath, AppPathBuf, PathArithmetic};
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::name_filter::NameFilter;
use cmdr_fs::os_error::OsErrorClass;
use cmdr_fs::testing::{UnreadableFolder, test_volume_id, wait_until_async};
use cmdr_fs::volume::{BackendKind, InMemoryVolume, Volume, VolumeError};
use cmdr_operation_log::types::{Initiator, OperationId};

use crate::carry_on_drive_tests::{Between, FILES, Faulty, OnDisk};
use crate::testing::{app_path_buf, app_path_bufs, app_path_of};
use crate::transfer::volume::{FaultyOp, FaultyVolume};
use crate::types::{ConflictResolution, NotTransferred, SourceItemOutcome, VolumeCopyConfig, WriteCompleteEvent};
use crate::undo_test_support::{Journaled, Overwrites, Route};

const BAD: &str = "photos/deep/c.txt";

/// Copies the `.txt` files of `picked` to the end, answering a clash it asks about with Overwrite.
async fn copy_the_txt_files(
    journaled: &Journaled,
    route: Route,
    picked: Vec<AppPathBuf>,
    into: &AppPath,
    policy: ConflictResolution,
) -> (OperationId, WriteCompleteEvent) {
    let config = VolumeCopyConfig {
        only_files: NameFilter {
            include: vec!["*.txt".to_owned()],
            exclude: Vec::new(),
        },
        conflict_resolution: policy,
        progress_interval_ms: 0,
        ..VolumeCopyConfig::default()
    };
    let started = journaled
        .engine
        .start_volume_copy(
            Overwrites::on(journaled),
            test_volume_id(route.from),
            picked,
            test_volume_id(route.to),
            into.wire().into_owned(),
            config,
            Initiator::User,
            None,
        )
        .await
        .expect("the copy starts");
    let events = &journaled.events;
    wait_until_async(Duration::from_secs(10), "the copy settles", || {
        !events.settled.lock_ignore_poison().is_empty()
    })
    .await;
    journaled.log.writer().flush_blocking().expect("the journal drains");
    let complete = events.complete.lock_ignore_poison().first().cloned();
    let failed = events.errors.lock_ignore_poison();
    let complete = complete.unwrap_or_else(|| panic!("it goes through: {failed:?}"));
    (OperationId::from_wire(started.operation_id), complete)
}

async fn on_the_disk(rig: &OnDisk, picked: &[&str], policy: ConflictResolution) -> (OperationId, WriteCompleteEvent) {
    let picked = picked.iter().map(|name| app_path_of(&rig.dir.join("from").join(name)));
    let into = app_path_of(&rig.dir.join("to"));
    copy_the_txt_files(
        &rig.journaled,
        Route::on_the_disk(false),
        picked.collect(),
        &into,
        policy,
    )
    .await
}

async fn between(rig: &Between, picked: &[&str], policy: ConflictResolution) -> (OperationId, WriteCompleteEvent) {
    let route = Route {
        is_move: false,
        from: "src",
        to: "dst",
    };
    let picked: Vec<_> = picked.iter().map(|name| format!("/{name}")).collect();
    let picked = app_path_bufs(picked.iter().map(String::as_str));
    copy_the_txt_files(&rig.journaled, route, picked, &app_path_buf("/"), policy).await
}

fn write(path: &Path) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("mkdir");
    std::fs::write(path, "more").expect("write");
}

async fn put(volume: &InMemoryVolume, path: &str) {
    let path = app_path_buf(&format!("/{path}"));
    let folder = PathArithmetic::parent(&*path).expect("a folder");
    volume.create_directory_all(folder).await.expect("a folder");
    volume.create_file(&path, b"more").await.expect("a file");
}

async fn stands(volume: &InMemoryVolume, path: &str) -> bool {
    volume.entry_kind(&app_path_buf(&format!("/{path}"))).await.is_ok()
}

/// The source's bytes for `path` can't be read, however often anybody tries.
fn unread(path: &str) -> impl FnOnce(Faulty) -> Faulty {
    let path = format!("/{path}");
    move |source| {
        let error = VolumeError::io_of_class("the drive couldn't read it", OsErrorClass::Io);
        source
            .failing_call_at(FaultyOp::OpenReadStream, path, 1, error)
            .for_good()
    }
}

/// No `.tmp` file was opened.
fn assert_read_only_what_goes(rig: &Between) {
    let journal = rig.source.journal();
    let opened = journal.iter().filter(|(op, _)| *op == FaultyOp::OpenReadStream);
    let left_out: Vec<_> = opened.filter(|(_, path)| path.wire().ends_with(".tmp")).collect();
    assert!(
        left_out.is_empty(),
        "❗ it read what the filter leaves out: {left_out:?}"
    );
}

fn list_of(complete: &WriteCompleteEvent) -> &NotTransferred {
    complete.not_transferred.as_ref().expect("❗ it says what failed")
}

/// The one item `complete` lists, by its path.
fn the_only_item(complete: &WriteCompleteEvent) -> &str {
    let list = list_of(complete);
    assert_eq!((list.files, list.items.len()), (1, 1), "{list:?}");
    &list.items[0].path
}

/// `(landed, skipped, left out by the filter)`. The event's `files_processed` holds the skipped ones too.
fn counts(complete: &WriteCompleteEvent) -> (usize, usize, usize) {
    (
        complete.files_processed - complete.files_skipped,
        complete.files_skipped,
        complete.left_out_by_filter,
    )
}

// ---- A file that fails ----

/// Left out by the filter, skipped for a clash, and failed: three counts, and ❗ a file left out is never
/// read, though each of these would fail if it were (and the third in a row would stop the copy).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn left_out_skipped_and_failed_are_counted_apart() {
    let left_out = [
        "photos/deep/a.tmp",
        "photos/deep/b.tmp",
        "photos/deep/c.tmp",
        "loose.tmp",
    ];
    let picked = ["photos", "zeta", "loose.tmp"];
    let expected = (FILES.len() - 2, 2, left_out.len());

    let unreadable: Vec<_> = left_out.iter().copied().chain([BAD]).collect();
    let rig = OnDisk::new(true, false, &unreadable);
    for path in left_out {
        write(&rig.dir.join("from").join(path));
    }
    write(&rig.dir.join("to/photos/a.txt"));
    let (id, complete) = on_the_disk(&rig, &picked, ConflictResolution::Skip).await;
    assert_eq!(counts(&complete), expected, "{complete:?}");
    assert!(the_only_item(&complete).ends_with(BAD), "{complete:?}");
    assert_eq!(rig.journaled.row(&id).items_skipped, Some(2));
    assert!(left_out.iter().all(|path| !rig.dir.join("to").join(path).exists()));

    for ops in [1, 4] {
        let rig = Between::new(true, BackendKind::Local, ops, unread(BAD)).await;
        for path in left_out {
            put(rig.source.inner(), path).await;
        }
        put(&rig.dest, "photos/a.txt").await;
        let (id, complete) = between(&rig, &picked, ConflictResolution::Skip).await;
        assert_eq!(counts(&complete), expected, "{ops} at once: {complete:?}");
        assert_eq!(the_only_item(&complete), format!("/{BAD}"));
        assert_eq!(rig.journaled.row(&id).items_skipped, Some(2));
        assert_read_only_what_goes(&rig);
        for path in left_out {
            assert!(!stands(&rig.dest, path).await, "{path}");
        }
    }
}

/// A folder with nothing of its own to land, above the one file that failed: the folders come over, the
/// file is the one item, and the picked folder counts as failed, ❌ not as done.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_the_filter_empties_above_a_failed_file() {
    let (left_out, bad) = ("album/cover.tmp", "album/in/bad.txt");
    let rig = OnDisk::new(true, false, &[bad]);
    for path in [left_out, bad] {
        write(&rig.dir.join("from").join(path));
    }
    let (_, complete) = on_the_disk(&rig, &["album", "zeta"], ConflictResolution::Skip).await;
    assert_eq!(counts(&complete), (1, 1, 1), "{complete:?}");
    assert!(the_only_item(&complete).ends_with(bad), "{complete:?}");
    assert!(rig.dir.join("to/album/in").is_dir());
    assert!(!rig.dir.join("to").join(left_out).exists() && !rig.dir.join("to").join(bad).exists());
    assert_album_failed(&rig.journaled);

    for ops in [1, 4] {
        let rig = Between::new(true, BackendKind::Local, ops, unread(bad)).await;
        for path in [left_out, bad] {
            put(rig.source.inner(), path).await;
        }
        let (_, complete) = between(&rig, &["album", "zeta"], ConflictResolution::Skip).await;
        assert_eq!(counts(&complete), (1, 1, 1), "{ops} at once: {complete:?}");
        assert_eq!(the_only_item(&complete), format!("/{bad}"));
        assert!(stands(&rig.dest, "album/in").await);
        assert!(!stands(&rig.dest, left_out).await && !stands(&rig.dest, bad).await);
        assert_read_only_what_goes(&rig);
        assert_album_failed(&rig.journaled);
    }
}

fn assert_album_failed(journaled: &Journaled) {
    let done = journaled.events.source_items_done.lock_ignore_poison();
    let album = done.iter().rfind(|event| event.source_path.ends_with("album"));
    assert_eq!(album.expect("a verdict").outcome, SourceItemOutcome::Failed);
}

// ---- A folder that fails ----

/// Nobody saw what's in a folder that won't open, so ❗ nothing in it counts as left out by the filter
/// either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_closed_folder_is_one_item_and_the_filter_counts_nothing_in_it() {
    let (inside, outside) = ("photos/deep/hidden.tmp", "photos/seen.tmp");
    let landed = FILES.iter().filter(|path| !path.starts_with("photos/deep")).count();

    let rig = OnDisk::new(true, false, &[]);
    for path in [inside, outside] {
        write(&rig.dir.join("from").join(path));
    }
    let closed = UnreadableFolder::at(&rig.dir.join("from/photos/deep"));
    let (_, complete) = on_the_disk(&rig, &["photos", "zeta"], ConflictResolution::Skip).await;
    drop(closed);
    assert_eq!(counts(&complete), (landed, 1, 1), "{complete:?}");
    assert!(the_only_item(&complete).ends_with("photos/deep"), "{complete:?}");
    assert!(list_of(&complete).items[0].holds_uncounted);

    for kind in [BackendKind::Local, BackendKind::Smb] {
        let rig = Between::new(true, kind, 1, |source| source).await;
        for path in [inside, outside] {
            put(rig.source.inner(), path).await;
        }
        rig.source.inner().set_unreadable_folder(&app_path_buf("/photos/deep"));
        let (_, complete) = between(&rig, &["photos", "zeta"], ConflictResolution::Skip).await;
        assert_eq!(counts(&complete), (landed, 1, 1), "{kind:?}: {complete:?}");
        assert_eq!(the_only_item(&complete), "/photos/deep");
        assert!(list_of(&complete).items[0].holds_uncounted);
    }
}

/// A folder the destination won't make stays out whole, and the list counts the files the copy was to
/// take, ❗ not the ones the filter had left out.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_that_fails_whole_counts_only_the_files_the_filter_takes() {
    for ops in [1, 4] {
        let rig = Between::new(true, BackendKind::Local, ops, |source| source).await;
        put(rig.source.inner(), "photos/deep/left.tmp").await;
        let denied = VolumeError::PermissionDenied {
            path: "/photos/deep".to_owned(),
            raw_os_error: None,
        };
        let dest = FaultyVolume::wrapping(Arc::clone(&rig.dest))
            .failing_call_at(FaultyOp::CreateDirectory, "/photos/deep", 1, denied)
            .for_good();
        let volumes = rig.journaled.engine.volumes();
        volumes.register(&test_volume_id("dst"), dest.arc() as Arc<dyn Volume>);
        let (_, complete) = between(&rig, &["photos", "zeta"], ConflictResolution::Skip).await;
        let list = list_of(&complete);
        assert_eq!((list.files, list.items.len()), (3, 1), "{list:?}");
        assert_eq!(
            counts(&complete),
            (FILES.len() - 3, 3, 1),
            "{ops} at once: {complete:?}"
        );
    }
}

// ---- A folder over a file ----

/// The filter empties `notes`, and a FILE has its name at the destination. The switch changes nothing
/// about who keeps the name (`only_some_files_tests.rs`): between volumes an Overwrite answered for this
/// very clash gives it to the folder, also when another file of the copy fails, and one for everything
/// leaves the file, as the disk always does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_the_filter_empties_takes_a_files_name_only_when_that_clash_was_answered() {
    let picked = ["notes", "photos"];
    for policy in [ConflictResolution::Stop, ConflictResolution::Overwrite] {
        let rig = OnDisk::new(true, false, &[BAD]);
        write(&rig.dir.join("from/notes/n.tmp"));
        write(&rig.dir.join("to/notes"));
        let (_, complete) = on_the_disk(&rig, &picked, policy).await;
        assert!(rig.dir.join("to/notes").is_file(), "❗ {policy:?}: their file is gone");
        assert!(the_only_item(&complete).ends_with(BAD), "{complete:?}");
        assert_eq!(complete.left_out_by_filter, 1);

        let rig = Between::new(true, BackendKind::Local, 1, unread(BAD)).await;
        put(rig.source.inner(), "notes/n.tmp").await;
        put(&rig.dest, "notes").await;
        let (_, complete) = between(&rig, &picked, policy).await;
        let is_folder = rig.dest.is_directory(&app_path_buf("/notes")).await.expect("it stands");
        assert_eq!(is_folder, policy == ConflictResolution::Stop, "❗ {policy:?}");
        assert!(!stands(&rig.dest, "notes/n.tmp").await);
        assert_eq!(the_only_item(&complete), format!("/{BAD}"));
        assert_eq!(complete.left_out_by_filter, 1);
        assert_read_only_what_goes(&rig);
    }
}
