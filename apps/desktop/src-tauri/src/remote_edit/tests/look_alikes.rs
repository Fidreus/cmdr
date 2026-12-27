//! Another server answers under the same id between two saves: a NAS whose disks aren't up yet, or a
//! box that took over its name. What it holds, or lacks, says nothing of the file being edited.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cmdr_fs::app_path;
use cmdr_fs::app_path::AppPath;
use cmdr_fs::volume::{InMemoryVolume, Volume as _, VolumeError};
use cmdr_network::smb_same_share::AppSamePlace;
use cmdr_operation_log::types::Initiator;
use cmdr_operations::testing::CollectorEventSink;
use cmdr_remote_edit::{Action, StopHow, Ticket};

use super::super::wire::{RemoteEditStatus, RemoteEditUnsentReason};
use super::rig::{ORIGINAL, Rig, file};
use super::{act, entry_id, is_kept, is_saved};

const MINE: &[u8] = b"listen 8080;\n";
const OURS: u64 = 1;
const ANOTHER: u64 = 2;

async fn open_on_a_place_that_tells() -> (Rig, PathBuf) {
    let server = InMemoryVolume::new("testnas");
    server.is_the_place(OURS);
    let rig = Rig::on(server).await;
    let copy = rig.open(true).await;
    (rig, copy)
}

/// Whatever it knows of what answers there.
fn is_waiting(rig: &Rig) -> bool {
    matches!(
        rig.status(),
        Some(RemoteEditStatus::Waiting | RemoteEditStatus::Unrecognized { .. })
    )
}

async fn names(rig: &Rig) -> Vec<String> {
    let entries = rig
        .server()
        .list_directory(app_path!("/etc"), None)
        .await
        .expect("lists");
    entries.iter().map(|entry| entry.name.wire().into_owned()).collect()
}

/// Its file is the very one there, by size and date, so only the place tells them apart.
#[tokio::test]
async fn a_save_never_goes_over_the_same_file_in_another_place() {
    let (rig, copy) = open_on_a_place_that_tells().await;
    rig.server().is_the_place(ANOTHER);
    rig.save_and_wait(&copy, MINE).await;
    rig.until("it waits", is_waiting).await;
    assert_eq!(rig.on_server(file()).await.as_deref(), Some(ORIGINAL));

    // Still another place however often it's asked. Then the disks are up.
    for _ in 0..5 {
        rig.advance(Duration::from_secs(30));
        tokio::task::yield_now().await;
        assert!(is_waiting(&rig));
    }
    rig.server().is_the_place(OURS);
    rig.until("somebody asks again", |rig| {
        rig.advance(Duration::from_secs(30));
        is_saved(rig)
    })
    .await;
    assert_eq!(rig.on_server(file()).await.as_deref(), Some(MINE));
}

#[tokio::test]
async fn a_file_thats_missing_or_different_in_another_place_is_neither_gone_nor_changed() {
    for is_there in [false, true] {
        let (rig, copy) = open_on_a_place_that_tells().await;
        rig.server().is_the_place(ANOTHER);
        match is_there {
            true => rig.somebody_saves(b"theirs, and longer"),
            false => rig.server().delete(file()).await.expect("deleted"),
        }
        rig.save_and_wait(&copy, MINE).await;
        rig.until("it waits", is_waiting).await;
        assert_eq!(names(&rig).await.len(), usize::from(is_there));
    }
}

#[tokio::test]
async fn a_copy_beside_a_gone_file_never_lands_in_another_place() {
    let (rig, copy) = open_on_a_place_that_tells().await;
    rig.server().delete(file()).await.expect("deleted");
    rig.save_and_wait(&copy, MINE).await;
    rig.until("it's gone", |rig| {
        matches!(rig.status(), Some(RemoteEditStatus::Refused { .. }))
    })
    .await;
    rig.server().is_the_place(ANOTHER);
    act(&rig, Action::SaveAsNewFile);
    rig.until("it waits", is_waiting).await;
    assert!(names(&rig).await.is_empty());
}

/// What it knows the place by is in the record, so a restart changes nothing.
#[tokio::test]
async fn a_place_is_still_known_at_the_next_launch() {
    let (mut rig, copy) = open_on_a_place_that_tells().await;
    rig.set(|settings| settings.upload_on_save = false);
    rig.save_and_wait(&copy, MINE).await;
    rig.until("it's unsent", |rig| is_kept(rig, RemoteEditUnsentReason::Manual))
        .await;
    rig.relaunch().await;
    rig.server().is_the_place(ANOTHER);
    act(&rig, Action::UploadNow);
    rig.until("it waits", is_waiting).await;
    assert_eq!(rig.on_server(file()).await.as_deref(), Some(ORIGINAL));
}

// ── A share, told by the numbers behind the names in its top folder ─────────────────────────────

fn files() -> [&'static AppPath; 3] {
    [app_path!("/a.conf"), app_path!("/b.conf"), app_path!("/c.conf")]
}

/// A share whose top folder holds nothing but [`files`], each open in an editor.
async fn three_open_on_a_share() -> (Rig, [PathBuf; 3]) {
    let rig = Rig::new().await;
    let server = rig.server();
    server.delete(file()).await.expect("deleted");
    server.delete(app_path!("/etc")).await.expect("deleted");
    for file in files() {
        server.create_file(file, ORIGINAL).await.expect("a file");
    }
    server.is_a_share_told_by(131_073, Arc::new(AppSamePlace));
    let [a, b, c] = files();
    let copies = [
        rig.open_at(a, true).await,
        rig.open_at(b, true).await,
        rig.open_at(c, true).await,
    ];
    (rig, copies)
}

async fn holds(rig: &Rig, file: &AppPath, content: &[u8]) -> bool {
    rig.on_server(file).await.as_deref() == Some(content)
}

/// ❗ Each save gives its file a new number, so what every OTHER session knows the share by goes stale
/// with it. It mustn't end with a share that reads as another one to the last of them.
#[tokio::test]
async fn saving_the_other_files_of_a_share_never_makes_it_another_place() {
    let (rig, copies) = three_open_on_a_share().await;
    for (file, copy) in files().into_iter().zip(&copies) {
        rig.save_and_wait(copy, MINE).await;
        rig.until("it's saved", |rig| {
            matches!(rig.status_of(file), Some(RemoteEditStatus::Saved { .. }))
        })
        .await;
        assert!(holds(&rig, file, MINE).await);
        // Idle, so the server ends the connection: from here on only the numbers tell.
        rig.server().hangs_up();
    }
}

// ── Nobody there ────────────────────────────────────────────────────────────────────────────────

/// A phone, a disk, and a server that times out never say that they're gone, so nothing says when they're
/// back either.
#[tokio::test]
async fn a_wait_goes_on_until_a_place_without_a_connection_to_speak_of_answers() {
    let rig = Rig::new().await;
    let copy = rig.open(true).await;
    let away = VolumeError::NotConnected("it doesn't answer".to_owned());
    rig.server().set_stat_answering(file(), away);
    rig.save_and_wait(&copy, MINE).await;
    rig.until("it waits", is_waiting).await;
    for _ in 0..5 {
        rig.next_ask().await;
        assert!(is_waiting(&rig));
    }

    rig.server().clear_stats_failing();
    rig.until("somebody asks again", |rig| {
        rig.advance(Duration::from_secs(30));
        is_saved(rig)
    })
    .await;
    assert_eq!(rig.on_server(file()).await.as_deref(), Some(MINE));
}

/// A file somebody else saves the way most apps do: a new one in its place, with a new number.
async fn somebody_replaces(rig: &Rig, file: &AppPath, content: &[u8]) {
    rig.server().delete(file).await.expect("deleted");
    rig.server().create_file(file, content).await.expect("a file");
}

fn unrecognized(rig: &Rig, file: &AppPath) -> Option<u64> {
    match rig.status_of(file) {
        Some(RemoteEditStatus::Unrecognized { place }) => Some(place),
        _ => None,
    }
}

fn accept(rig: &Rig, file: &AppPath, place: u64) {
    let id = {
        let rows = rig.host.list().sessions;
        let row = rows.into_iter().find(|row| *row.path == *file.wire());
        row.expect("a row").session_id
    };
    assert!(rig.host.accept_place(&id, Ticket(place)));
}

/// ❗ "It's my server" is said of a server, not of a file: once is enough for every save that waits for it.
/// Not for one that knows another server, or that something else answers.
#[tokio::test]
async fn one_yes_is_for_every_save_that_waits_for_that_server() {
    let (rig, copies) = three_open_on_a_share().await;
    let [a, b, c] = files();
    // Known from another server, which answered for a while.
    let elsewhere = app_path!("/d.conf");
    rig.server().is_a_share_told_by(999_999, Arc::new(AppSamePlace));
    rig.server().create_file(elsewhere, ORIGINAL).await.expect("a file");
    let fourth = rig.open_at(elsewhere, true).await;
    // And now something neither of them knows.
    rig.server().is_a_share_told_by(555_555, Arc::new(AppSamePlace));
    rig.server().hangs_up();

    for copy in copies.iter().chain([&fourth]) {
        rig.save_and_wait(copy, MINE).await;
    }
    for file in [a, b, c, elsewhere] {
        rig.until("it says that something else is there", |rig| {
            rig.advance(Duration::from_secs(3));
            unrecognized(rig, file).is_some()
        })
        .await;
    }

    accept(&rig, a, unrecognized(&rig, a).expect("it's shown"));
    for file in [a, b, c] {
        rig.until("it's saved", |rig| {
            matches!(rig.status_of(file), Some(RemoteEditStatus::Saved { .. }))
        })
        .await;
        assert!(holds(&rig, file, MINE).await);
    }
    assert!(
        unrecognized(&rig, elsewhere).is_some(),
        "nobody said that of its server"
    );
    assert!(holds(&rig, elsewhere, ORIGINAL).await);
}

/// Colleagues saved most files of the share while nobody here did, so nothing proves that it's the same.
/// ❗ Only a person's word makes it so, and what the file holds is still looked at first.
#[tokio::test]
async fn a_share_that_changed_beyond_recognition_waits_for_a_persons_word() {
    for is_ours_changed_too in [false, true] {
        let (rig, copies) = three_open_on_a_share().await;
        let [a, b, c] = files();
        for file in [b, c] {
            somebody_replaces(&rig, file, b"theirs").await;
        }
        if is_ours_changed_too {
            somebody_replaces(&rig, a, b"theirs, and longer").await;
        }
        rig.server().hangs_up();
        rig.save_and_wait(&copies[0], MINE).await;
        for _ in 0..3 {
            rig.next_ask().await;
            rig.until("it says that something else is there", |rig| {
                unrecognized(rig, a).is_some()
            })
            .await;
        }
        assert!(!holds(&rig, a, MINE).await, "nothing goes there by itself");

        accept(&rig, a, unrecognized(&rig, a).expect("it's shown"));
        if is_ours_changed_too {
            rig.until("it asks about the file", |rig| {
                matches!(rig.status_of(a), Some(RemoteEditStatus::Conflict { .. }))
            })
            .await;
            assert!(holds(&rig, a, b"theirs, and longer").await);
        } else {
            rig.until("it's saved", |rig| {
                matches!(rig.status_of(a), Some(RemoteEditStatus::Saved { .. }))
            })
            .await;
            assert!(holds(&rig, a, MINE).await);
        }
    }
}

/// ❗ What a save learns of its place is news to those who know the same one. Another server answered for a
/// while, and a file was opened and saved there: that makes it nobody else's.
#[tokio::test]
async fn a_save_on_another_server_tells_the_files_of_the_first_one_nothing() {
    let rig = Rig::new().await;
    let [a, b, _] = files();
    let share = |own| rig.server().is_a_share_told_by(own, Arc::new(AppSamePlace));
    rig.server().create_file(a, ORIGINAL).await.expect("a file");
    share(131_073);
    let first = rig.open_at(a, true).await;

    share(999_999);
    rig.server().create_file(b, ORIGINAL).await.expect("a file");
    let second = rig.open_at(b, true).await;
    rig.save_and_wait(&second, MINE).await;
    rig.until("it's saved there", |rig| {
        matches!(rig.status_of(b), Some(RemoteEditStatus::Saved { .. }))
    })
    .await;

    rig.save_and_wait(&first, MINE).await;
    rig.until("it says that something else is there", |rig| {
        rig.advance(Duration::from_secs(3));
        unrecognized(rig, a).is_some()
    })
    .await;
    assert!(holds(&rig, a, ORIGINAL).await);
}

/// ❗ The operation log's Roll back and an agent's undo know the entry alone. The session it belongs to knows
/// the place, also once it ended.
#[tokio::test]
async fn an_undo_from_the_operation_log_stays_off_another_place() {
    for is_over in [false, true] {
        let (rig, copy) = open_on_a_place_that_tells().await;
        rig.save_and_wait(&copy, MINE).await;
        rig.until("it's saved", is_saved).await;
        let entry = entry_id(&rig);
        if is_over {
            act(&rig, Action::Stop(StopHow::UploadFirst));
            rig.until("it's over", |rig| rig.row().is_none()).await;
        }
        let undo = || async {
            let events = Arc::new(CollectorEventSink::new());
            let entry = [entry.clone()];
            rig.engine().undo_operations(&entry, Initiator::Agent, events).await;
        };
        rig.server().is_the_place(ANOTHER);
        undo().await;
        assert_eq!(rig.on_server(file()).await.as_deref(), Some(MINE), "over: {is_over}");
        rig.server().is_the_place(OURS);
        undo().await;
        assert_eq!(
            rig.on_server(file()).await.as_deref(),
            Some(ORIGINAL),
            "over: {is_over}"
        );
    }
}
