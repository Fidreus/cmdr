//! Attacks on Retry of what stayed (`carry_on_retry_tests.rs`): ❗ what the first run landed is the only
//! copy of a moved file, so nothing a Retry brings may take its place, whatever the policy, and items whose
//! places cross each other go through together.

use std::collections::HashSet;
#[cfg(unix)]
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::{TestDir, test_volume_id};
use cmdr_fs::volume::{InMemoryVolume, Volume, VolumeError};

use crate::carry_on_retry_tests::{Drive, Volumes, put, stands};
use crate::testing::{app_path_buf, app_path_of};
use crate::transfer::volume::{FaultyOp, FaultyVolume};
use crate::types::{ConflictResolution, RetryOutcome};
use crate::undo_test_support::{Journaled, Route};
#[cfg(unix)]
use crate::{
    conflict_slot::ArmedConflict,
    host::{OperationEventSink, SinkDecorator},
    types::WriteOperationError,
    undo_test_support::KeepsRows,
};
use cmdr_operation_log::types::OperationId;

const OVERWRITES: [ConflictResolution; 2] = [ConflictResolution::Overwrite, ConflictResolution::Stop];

async fn text_at(volume: &InMemoryVolume, path: &str) -> Option<String> {
    let mut stream = volume.open_read_stream(&app_path_buf(path)).await.ok()?;
    let mut all = Vec::new();
    while let Some(chunk) = stream.next_chunk().await {
        all.extend_from_slice(&chunk.expect("a chunk"));
    }
    Some(String::from_utf8(all).expect("text"))
}

/// Two picked items share a name; the one that failed must not replace the one that landed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn between_volumes_a_retry_never_replaces_what_the_first_run_moved() {
    for policy in OVERWRITES {
        // ❗ The one that fails comes first: a later one meets the landed file as a clash, and is skipped.
        for (picked, bad, good, place) in [
            (["/one/x.txt", "/two/x.txt"], "/one/x.txt", "/two/x.txt", "/to/x.txt"),
            (["/one/f", "/two/f"], "/one/f/x.txt", "/two/f/x.txt", "/to/f/x.txt"),
        ] {
            let cell = format!("{policy:?}, {bad}");
            let rig = Volumes::new(&[good, bad], FaultyOp::OpenReadStream, [bad, "/none"]).await;
            let route = Route {
                is_move: true,
                from: "src",
                to: "dst",
            };
            let sources = picked.map(app_path_buf).to_vec();
            let sink = rig.journaled.keeping_rows();
            let id = rig
                .journaled
                .transfer(route, sources, &app_path_buf("/to"), policy, sink)
                .await;
            assert!(rig.journaled.partly_done(&id).can_retry, "{cell}");
            assert_eq!(text_at(&rig.dst, place).await.as_deref(), Some(good), "{cell}");

            rig.journaled.retry(&id).await;

            assert_eq!(
                text_at(&rig.dst, place).await.as_deref(),
                Some(good),
                "❗ {cell}: the only copy"
            );
            assert!(stands(&rig.src, bad).await, "❗ {cell}: the original");
        }
    }
}

/// The same with a folder that stayed whole, whose files meet the ones another folder of its name landed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_that_stayed_whole_never_replaces_what_the_first_run_moved() {
    let (good, bad) = ("/two/f/x.txt", "/one/f/x.txt");
    let rig = Volumes::new(&[good, bad], FaultyOp::OpenReadStream, ["/none", "/none"]).await;
    rig.src.set_unreadable_folder(&app_path_buf("/one/f"));
    let route = Route {
        is_move: true,
        from: "src",
        to: "dst",
    };
    let sources = ["/one/f", "/two/f"].map(app_path_buf).to_vec();
    let sink = rig.journaled.keeping_rows();
    let overwrite = ConflictResolution::Overwrite;
    let id = rig
        .journaled
        .transfer(route, sources, &app_path_buf("/to"), overwrite, sink)
        .await;
    assert!(rig.journaled.partly_done(&id).can_retry);
    rig.src.clear_unreadable_folders();

    rig.journaled.retry(&id).await;

    assert_eq!(
        text_at(&rig.dst, "/to/f/x.txt").await.as_deref(),
        Some(good),
        "❗ the only copy"
    );
    assert!(stands(&rig.src, bad).await, "❗ the original");
}

struct Disk {
    journaled: Journaled,
    drive: Arc<Drive>,
    dir: TestDir,
}

impl Disk {
    fn staging(files: &[&str], bad: &[&str]) -> Self {
        let dir = TestDir::new("carry-on-attack");
        for file in files {
            let path = dir.join(file);
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("mkdir");
            std::fs::write(path, file).expect("write");
        }
        std::fs::create_dir(dir.join("to")).expect("mkdir");
        let spots: HashSet<_> = bad.iter().map(|path| dir.join(path)).collect();
        let drive = Arc::new(Drive(Mutex::new(spots)));
        let journaled = Journaled::with(|engine| {
            (engine.own_writes(drive.clone()).carrying_on_past_failures()).items_on_another_disk(|_| true)
        });
        Self { journaled, drive, dir }
    }

    async fn moves(&self, picked: &[&str], policy: ConflictResolution) -> OperationId {
        let picked: Vec<AppPathBuf> = picked.iter().map(|path| app_path_of(&self.dir.join(path))).collect();
        let (into, sink) = (app_path_of(&self.dir.join("to")), self.journaled.keeping_rows());
        let route = Route::on_the_disk(true);
        let id = self.journaled.transfer(route, picked, &into, policy, sink).await;
        self.drive.0.lock_ignore_poison().clear();
        id
    }

    fn read(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(self.dir.join(path)).ok()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn on_the_disk_a_retry_never_replaces_what_the_first_run_moved() {
    for policy in OVERWRITES {
        let rig = Disk::staging(&["one/x.txt", "two/X.txt"], &["one/x.txt"]);
        let id = rig.moves(&["one/x.txt", "two/X.txt"], policy).await;
        assert!(rig.journaled.partly_done(&id).can_retry);
        assert_eq!(rig.read("to/X.txt").as_deref(), Some("two/X.txt"));
        if rig.read("to/x.txt").is_none() {
            // Two names here, and no clash.
            return;
        }

        rig.journaled.retry(&id).await;

        assert_eq!(
            rig.read("to/X.txt").as_deref(),
            Some("two/X.txt"),
            "❗ {policy:?}: the only copy"
        );
        assert_eq!(
            rig.read("one/x.txt").as_deref(),
            Some("one/x.txt"),
            "❗ {policy:?}: the original"
        );
    }
}

/// A folder that stayed whole, and a file of another folder of its name, are staged apart.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_and_a_file_headed_into_one_like_it_go_through_together() {
    use std::os::unix::fs::PermissionsExt as _;
    for picked in [["one/f", "two/F"], ["two/F", "one/f"]] {
        let rig = Disk::staging(&["one/f/a.txt", "two/F/b.txt", "two/F/c.txt"], &["two/F/b.txt"]);
        let set_mode = |mode| {
            std::fs::set_permissions(rig.dir.join("one/f"), std::fs::Permissions::from_mode(mode)).expect("chmod");
        };
        if !rig.dir.join("ONE").exists() {
            // Two folders here, and nothing to say about one.
            return;
        }
        set_mode(0o000);
        let id = rig.moves(&picked, ConflictResolution::Skip).await;
        set_mode(0o755);
        let row = rig.journaled.partly_done(&id);
        assert!(row.can_retry, "{row:?}");

        let (_, complete) = rig.journaled.retry(&id).await;

        assert!(complete.not_transferred.is_none(), "{picked:?}: {complete:?}");
        for (from, to) in [
            ("one/f/a.txt", "to/f/a.txt"),
            ("two/F/b.txt", "to/f/b.txt"),
            ("two/F/c.txt", "to/f/c.txt"),
        ] {
            assert_eq!(rig.read(to).as_deref(), Some(from), "❗ {picked:?}");
            assert!(rig.read(from).is_none(), "{picked:?}: {from}");
        }
    }
}

/// Two folders whose names differ in letter case only are one folder on most disks.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn items_headed_into_one_folder_in_two_letter_cases_go_through_together() {
    let files = ["one/Album/a.txt", "two/album/b.txt", "one/Album/c.txt"];
    let rig = Disk::staging(&files, &files[..2]);
    let id = rig.moves(&["one/Album", "two/album"], ConflictResolution::Skip).await;
    assert!(rig.journaled.partly_done(&id).can_retry);

    let (_, complete) = rig.journaled.retry(&id).await;

    assert!(complete.not_transferred.is_none(), "{complete:?}");
    assert_eq!(rig.read("to/Album/a.txt").as_deref(), Some(files[0]));
    assert_eq!(rig.read("to/album/b.txt").as_deref(), Some(files[1]), "❗");
    assert!(rig.read(files[0]).is_none() && rig.read(files[1]).is_none());
}

/// ❗ A failed move's Retry takes the whole job again, what it never got to included, and the file that landed
/// first is still the only copy.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_retry_of_a_failed_move_never_replaces_what_it_moved() {
    for carries_on in [false, true] {
        let journaled = Journaled::with(|engine| match carries_on {
            true => engine.barrier_interval(Duration::ZERO).carrying_on_past_failures(),
            false => engine.barrier_interval(Duration::ZERO),
        });
        let make = |name: &str| Arc::new(InMemoryVolume::new(name).with_space_info(10_000_000, 10_000_000));
        let (src, dst) = (make("src"), make("dst"));
        let files = ["/one/x.txt", "/two/stops.txt", "/three/x.txt"];
        for file in files {
            put(&src, file).await;
        }
        dst.create_directory(&app_path_buf("/to")).await.expect("a folder");
        let faulty = FaultyVolume::wrapping(Arc::clone(&src)).with_max_concurrent_ops(1);
        let stops = VolumeError::StorageFull { message: "full".into() };
        let faulty = faulty
            .failing_call_at(FaultyOp::OpenReadStream, files[1], 1, stops)
            .arc();
        let volumes = journaled.engine.volumes();
        volumes.register(&test_volume_id("src"), faulty as Arc<dyn Volume>);
        let to: Arc<dyn Volume> = Arc::clone(&dst) as _;
        volumes.register(&test_volume_id("dst"), to);
        let route = Route {
            is_move: true,
            from: "src",
            to: "dst",
        };
        let (sources, sink) = (files.map(app_path_buf).to_vec(), journaled.keeping_rows());
        let overwrite = ConflictResolution::Overwrite;
        let id = journaled
            .transfer(route, sources, &app_path_buf("/to"), overwrite, sink)
            .await;
        assert_eq!(text_at(&dst, "/to/x.txt").await.as_deref(), Some(files[0]));
        assert!(!stands(&src, files[0]).await && stands(&src, files[2]).await);

        journaled.retry(&id).await;

        assert_eq!(
            text_at(&dst, "/to/x.txt").await.as_deref(),
            Some(files[0]),
            "❗ the only copy"
        );
        assert!(stands(&src, files[2]).await, "❗ the original");
        assert!(stands(&dst, "/to/stops.txt").await, "the rest goes");
    }
}

/// ❗ And through a second stop: by then the landed file's own source is gone, so nothing in the third start says
/// that two items had shared its place.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_move_that_stopped_twice_never_replaces_what_its_first_run_moved() {
    let journaled = Journaled::with(|engine| engine.barrier_interval(Duration::ZERO));
    let make = |name: &str| Arc::new(InMemoryVolume::new(name).with_space_info(10_000_000, 10_000_000));
    let (src, dst) = (make("src"), make("dst"));
    let files = ["/one/x.txt", "/two/stops.txt", "/three/x.txt"];
    for file in files {
        put(&src, file).await;
    }
    dst.create_directory(&app_path_buf("/to")).await.expect("a folder");
    // Stops at the second file, once each time it's called.
    let serves_a_stop = || {
        let stops = VolumeError::StorageFull { message: "full".into() };
        let faulty = FaultyVolume::wrapping(Arc::clone(&src)).with_max_concurrent_ops(1);
        let faulty = faulty.failing_call_at(FaultyOp::OpenReadStream, files[1], 1, stops);
        let volumes = journaled.engine.volumes();
        volumes.register(&test_volume_id("src"), faulty.arc() as Arc<dyn Volume>);
    };
    serves_a_stop();
    let volumes = journaled.engine.volumes();
    let to: Arc<dyn Volume> = Arc::clone(&dst) as _;
    volumes.register(&test_volume_id("dst"), to);
    let route = Route {
        is_move: true,
        from: "src",
        to: "dst",
    };
    let (sources, sink) = (files.map(app_path_buf).to_vec(), journaled.keeping_rows());
    let overwrite = ConflictResolution::Overwrite;
    let first = journaled
        .transfer(route, sources, &app_path_buf("/to"), overwrite, sink)
        .await;
    serves_a_stop();
    journaled.events.settled.lock_ignore_poison().clear();
    let again = journaled.engine.retry_failed_operation(&first).await;
    let RetryOutcome::Started { operation_id } = again.expect("it starts") else {
        panic!("the row offers a Retry");
    };
    cmdr_fs::testing::wait_until_async(Duration::from_secs(5), "the retry settles", || {
        !journaled.events.settled.lock_ignore_poison().is_empty()
    })
    .await;
    let second = OperationId::from_wire(operation_id);
    assert!(stands(&src, files[1]).await, "it stopped twice");

    journaled.retry(&second).await;

    assert_eq!(
        text_at(&dst, "/to/x.txt").await.as_deref(),
        Some(files[0]),
        "❗ the only copy"
    );
    assert!(stands(&src, files[2]).await, "❗ the original");
    assert!(stands(&dst, "/to/stops.txt").await, "the rest goes");
}

/// Turns a folder at the destination into a link the moment somebody is asked about a clash, then answers Skip.
#[cfg(unix)]
struct SwapsAFolder {
    rows: KeepsRows,
    folder: PathBuf,
    elsewhere: PathBuf,
}

#[cfg(unix)]
impl SinkDecorator for SwapsAFolder {
    fn inner(&self) -> &dyn OperationEventSink {
        &self.rows
    }
    fn emit_conflict(&self, event: ArmedConflict) {
        std::fs::remove_dir_all(&self.folder).expect("it goes");
        std::os::unix::fs::symlink(&self.elsewhere, &self.folder).expect("a link");
        let event = event.into_event();
        let id = OperationId::from_wire(event.operation_id);
        let skip = ConflictResolution::Skip;
        let _ = self.rows.1.resolve_write_conflict(&id, event.conflict_id, skip, false);
    }
}

/// ❗ A folder looked at when the Retry began can be a link by the time its item's turn comes: an answer
/// can take a person an hour. The move stops there, ❌ never lands the item behind the link.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_that_becomes_a_link_while_a_person_is_asked_takes_nothing() {
    use std::os::unix::fs::PermissionsExt as _;
    let (first, second) = ("from/one/a.txt", "from/two/b.txt");
    for stages in [true, false] {
        let dir = TestDir::new("carry-on-swapped");
        for file in [first, second, "to/one/mine.txt", "to/two/mine.txt"] {
            let path = dir.join(file);
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("mkdir");
            std::fs::write(path, file).expect("write");
        }
        std::fs::create_dir(dir.join("elsewhere")).expect("mkdir");
        // A staged move can't read the files, and one inside a disk can't take them out of their folders.
        let bad = [first, second].map(|path| dir.join(path)).into_iter().collect();
        let drive = Arc::new(Drive(Mutex::new(bad)));
        let journaled = Journaled::with(|engine| match stages {
            true => (engine.own_writes(drive.clone()).carrying_on_past_failures()).items_on_another_disk(|_| true),
            false => engine.carrying_on_past_failures(),
        });
        let sink = Arc::new(SwapsAFolder {
            rows: KeepsRows(Arc::clone(&journaled.events), journaled.engine.clone()),
            folder: dir.join("to/two"),
            elsewhere: dir.join("elsewhere"),
        });
        let set_mode = |mode: u32| {
            for path in ["from/one", "from/two"] {
                std::fs::set_permissions(dir.join(path), std::fs::Permissions::from_mode(mode)).expect("chmod");
            }
        };
        set_mode(if stages { 0o755 } else { 0o555 });
        let picked = ["from/one", "from/two"]
            .map(|path| app_path_of(&dir.join(path)))
            .to_vec();
        let (route, into) = (Route::on_the_disk(true), app_path_of(&dir.join("to")));
        let asks = ConflictResolution::Stop;
        let id = journaled.transfer(route, picked, &into, asks, sink).await;
        set_mode(0o755);
        drive.0.lock_ignore_poison().clear();
        assert!(journaled.partly_done(&id).can_retry, "stages: {stages}");
        std::fs::write(dir.join("to/one/a.txt"), "mine").expect("write");
        journaled.events.settled.lock_ignore_poison().clear();

        journaled.engine.retry_failed_operation(&id).await.expect("it starts");
        cmdr_fs::testing::wait_until_async(Duration::from_secs(5), "the retry settles", || {
            !journaled.events.settled.lock_ignore_poison().is_empty()
        })
        .await;

        let link = std::fs::symlink_metadata(dir.join("to/two")).expect("it stands");
        assert!(link.is_symlink(), "stages: {stages}: it was swapped");
        assert!(
            !dir.join("elsewhere/b.txt").exists(),
            "❗ stages: {stages}: behind the link"
        );
        let errors = journaled.events.errors.lock_ignore_poison();
        for original in [first, second] {
            assert!(dir.join(original).exists(), "❗ stages: {stages}: {original}");
        }
        let reason = errors.first().map(|event| &event.error);
        assert!(
            matches!(reason, Some(WriteOperationError::DestinationNotAFolder { .. })),
            "stages: {stages}: {reason:?}"
        );
    }
}
