//! Editing a server's file, end to end but for the window, the network, and the OS: what an editor
//! does to the copy, through the real queue, store, and write engine, to what the server holds.

mod in_zip;
mod look_alikes;
mod places;
mod reading;
mod rig;
mod routing;
mod wipe;

use std::path::Path;
use std::sync::Arc;
#[cfg(unix)]
use std::sync::atomic::Ordering;
use std::time::Duration;

use cmdr_fs::app_path;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::metadata::AttributeState;
use cmdr_fs::volume::host::listings::RecordingListings;
use cmdr_fs::volume::{DirectoryChange, InMemoryVolume, SavedAccess, Volume as _};
use cmdr_operation_log::store::{open_read_connection, read_operation};
use cmdr_operation_log::types::{Initiator, NotRollbackableReason, OperationId, RollbackState};
use cmdr_operations::LeftoversKeptEvent;
use cmdr_operations::testing::CollectorEventSink;
use cmdr_remote_edit::{Action, ConflictAnswer, Event, QuitAnswer, StopHow, Ticket};

use self::rig::{ORIGINAL, Rig, file, server_id};
use super::outside::News;
use super::wire::{
    PutBackOutcome, PutBackTarget, RemoteEditNotOpened, RemoteEditNoticeKind, RemoteEditStatus, RemoteEditUnsentReason,
};

const MINE: &[u8] = b"listen 8080;\n";
const THEIRS: &[u8] = b"listen 443 ssl;\n";

fn act(rig: &Rig, action: Action) {
    assert!(rig.host.tell(rig.session_id().as_str(), Event::Acted(action)));
}

fn conflict(rig: &Rig) -> Option<u64> {
    match rig.status() {
        Some(RemoteEditStatus::Conflict { conflict, .. }) => Some(conflict),
        _ => None,
    }
}

fn is_saved(rig: &Rig) -> bool {
    matches!(rig.status(), Some(RemoteEditStatus::Saved { .. }))
}

fn is_kept(rig: &Rig, why: RemoteEditUnsentReason) -> bool {
    matches!(rig.status(), Some(RemoteEditStatus::Unsent { reason, .. }) if reason == why)
}

// ── Opening and saving ──────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn each_way_of_saving_reaches_the_server() {
    let rig = Rig::new().await;
    let copy = rig.open(true).await;
    assert_eq!(std::fs::read(&copy).expect("reads"), ORIGINAL);
    assert_eq!(rig.marked(), 1, "marked as downloaded before the app got it");
    assert!(cmdr_fs::private_file::is_private_to_current_user(&copy).expect("asks"));

    rig.save_and_wait(&copy, b"in place\n").await;
    rig.until_on_server(b"in place\n").await;

    let temp = copy.with_file_name(".site.conf.swp");
    std::fs::write(&temp, b"by rename\n").expect("written");
    std::fs::rename(&temp, &copy).expect("renamed");
    rig.touch(&copy);
    rig.quiet_second().await;
    rig.until_on_server(b"by rename\n").await;

    std::fs::remove_file(&copy).expect("removed");
    rig.touch(&copy);
    rig.save(&copy, b"anew\n");
    rig.quiet_until_on_server(b"anew\n").await;
    rig.until("the row says so", is_saved).await;
}

/// Nor does a server that dates a file anew at every rename make a save look like somebody else's.
#[tokio::test]
async fn saves_leave_one_file_and_no_question_on_a_server_that_dates_a_renamed_file_anew() {
    let rig = Rig::on(InMemoryVolume::new("testnas").with_renames_that_redate()).await;
    let copy = rig.open(true).await;
    for content in [MINE, THEIRS, b"once more\n"] {
        rig.save_and_wait(&copy, content).await;
        rig.until_on_server(content).await;
        rig.until("the row says so", is_saved).await;
    }
    let entries = rig.server().list_directory(app_path!("/etc"), None).await;
    let names: Vec<_> = entries
        .expect("lists")
        .iter()
        .map(|e| e.name.wire().into_owned())
        .collect();
    assert_eq!(names, ["site.conf"]);
}

#[tokio::test]
async fn a_burst_of_saves_goes_up_as_its_last_one() {
    let rig = Rig::new().await;
    let copy = rig.open(true).await;
    for n in 0..20 {
        rig.save(&copy, format!("save {n}\n").as_bytes());
    }
    rig.quiet_until_on_server(b"save 19\n").await;
}

#[tokio::test]
async fn a_file_opened_with_enter_shows_from_its_first_save() {
    let rig = Rig::new().await;
    let copy = rig.open(false).await;
    assert_eq!(rig.row(), None);
    assert!(!rig.is_awake(), "nobody watches it yet, so Cmdr may nap");
    rig.save_and_wait(&copy, MINE).await;
    rig.until("it shows", |rig| rig.row().is_some_and(|row| row.listed))
        .await;
    assert!(rig.is_awake());
}

#[tokio::test]
async fn a_file_thats_too_big_says_so_and_leaves_nothing() {
    let rig = Rig::new().await;
    let size = 3 * 1024 * 1024 * 1024;
    rig.server().set_reported_size(file(), size);
    let handed = rig.ask(true).await;
    rig.until("it says why", |rig| rig.why_not_opened().is_some()).await;
    let limit = super::server::BIGGEST_FILE;
    assert_eq!(
        rig.why_not_opened(),
        Some(RemoteEditNotOpened::TooLarge { size, limit })
    );
    rig.until("the session is gone", |rig| rig.session_folders() == 0).await;
    assert!(handed.lock_ignore_poison().is_empty());
}

#[tokio::test]
async fn a_download_can_be_canceled_and_says_nothing() {
    let slow = InMemoryVolume::new("testnas").with_read_chunk_delay(Duration::from_secs(600));
    let rig = Rig::on(slow).await;
    let handed = rig.ask(false).await;
    rig.until("the download shows", |rig| {
        matches!(rig.status(), Some(RemoteEditStatus::Opening { .. }))
    })
    .await;
    assert!(!rig.row().expect("a row").listed);
    act(&rig, Action::Stop(StopHow::TrashEdit));
    rig.until("nothing is left", |rig| {
        rig.row().is_none() && rig.session_folders() == 0
    })
    .await;
    assert!(handed.lock_ignore_poison().is_empty());
    assert_eq!(rig.why_not_opened(), None);
}

// ── One session per file ────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn opening_a_file_twice_opens_the_same_copy() {
    let rig = Rig::new().await;
    let first = rig.open(false).await;
    let second = rig.open(true).await;
    assert_eq!(first, second);
    assert_eq!(rig.session_folders(), 1);
    rig.until("F4 shows it", |rig| rig.row().is_some_and(|row| row.listed))
        .await;
}

#[tokio::test]
async fn two_presses_at_once_make_one_session() {
    let rig = Rig::new().await;
    let (first, second) = tokio::join!(rig.ask(true), rig.ask(true));
    rig.until("both apps get it", |_| {
        !first.lock_ignore_poison().is_empty() && !second.lock_ignore_poison().is_empty()
    })
    .await;
    assert_eq!(*first.lock_ignore_poison(), *second.lock_ignore_poison());
    assert_eq!(rig.session_folders(), 1);
}

#[tokio::test]
async fn a_clean_copy_is_refreshed_before_it_opens_again() {
    let rig = Rig::new().await;
    rig.open(true).await;
    rig.somebody_saves(THEIRS);
    let copy = rig.open(true).await;
    assert_eq!(std::fs::read(copy).expect("reads"), THEIRS);
}

/// ❗ A question about any file has every copy checked, which counts as a touch of each (on Linux and Windows
/// always). A file opened again within that quiet second came up as it was days ago, and its save met a conflict.
#[tokio::test]
async fn a_copy_touched_a_moment_ago_is_refreshed_before_it_opens_again() {
    let rig = Rig::new().await;
    let copy = rig.open(true).await;
    rig.somebody_saves(THEIRS);
    rig.touch(&copy);
    rig.until("the touch is heard", |rig| rig.is_touched()).await;
    let copy = rig.open(true).await;
    assert_eq!(std::fs::read(&copy).expect("reads"), THEIRS);
    rig.save(&copy, MINE);
    rig.quiet_until_on_server(MINE).await;
    assert_eq!(conflict(&rig), None);
}

/// The same moment, with a save in it that nobody has read yet.
#[tokio::test]
async fn a_save_from_a_moment_ago_opens_as_it_is() {
    let rig = Rig::new().await;
    let copy = rig.open(true).await;
    rig.somebody_saves(THEIRS);
    rig.save(&copy, MINE);
    let again = rig.open(true).await;
    assert_eq!(std::fs::read(again).expect("reads"), MINE);
    assert!(rig.trashed().is_empty());
    rig.quiet_second().await;
    rig.until("it's a question", |rig| conflict(rig).is_some()).await;
    assert_eq!(rig.on_server(file()).await.as_deref(), Some(THEIRS));
}

#[tokio::test]
async fn a_copy_with_an_unsent_edit_opens_as_it_is() {
    let rig = Rig::new().await;
    rig.set(|settings| settings.upload_on_save = false);
    let copy = rig.open(false).await;
    rig.save_and_wait(&copy, MINE).await;
    rig.until("it's unsent", |rig| is_kept(rig, RemoteEditUnsentReason::Manual))
        .await;
    rig.somebody_saves(THEIRS);
    let again = rig.open(false).await;
    assert_eq!(std::fs::read(again).expect("reads"), MINE);
    assert!(rig.trashed().is_empty());
}

// ── Someone else, and the network ───────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_file_an_editor_emptied_stays_whole_on_the_server_until_the_person_says_so() {
    let rig = Rig::new().await;
    let copy = rig.open(true).await;
    rig.save_and_wait(&copy, b"").await;
    rig.until("it asks", |rig| is_kept(rig, RemoteEditUnsentReason::Emptied))
        .await;
    assert_eq!(rig.on_server(file()).await.as_deref(), Some(ORIGINAL));
    act(&rig, Action::UploadNow);
    rig.until_on_server(b"").await;
}

#[tokio::test]
async fn a_changed_server_file_is_a_question_and_the_answer_goes_through() {
    let rig = Rig::new().await;
    let copy = rig.open(true).await;
    rig.somebody_saves(THEIRS);
    rig.save_and_wait(&copy, MINE).await;
    rig.until("it asks", |rig| conflict(rig).is_some()).await;
    assert_eq!(rig.on_server(file()).await.as_deref(), Some(THEIRS));
    let is_notice =
        |news: &News| matches!(news, News::Notice(_, notice) if notice.notice == RemoteEditNoticeKind::Conflict);
    rig.until("a notification asks too", |rig| {
        rig.world.news.lock_ignore_poison().iter().any(is_notice)
    })
    .await;

    let conflict = Ticket(conflict(&rig).expect("a conflict"));
    let answer = ConflictAnswer::SaveMineAsCopy;
    act(&rig, Action::ResolveConflict { conflict, answer });
    rig.until("mine is up", is_saved).await;
    let beside = app_path!("/etc/site (my edit).conf");
    assert_eq!(rig.on_server(beside).await.as_deref(), Some(MINE));
    assert_eq!(rig.on_server(file()).await.as_deref(), Some(THEIRS));
}

/// Nothing watches most servers, so whoever finds that a file changed there tells the panes.
#[tokio::test]
async fn a_pane_hears_of_the_servers_version_once_the_conflict_finds_it() {
    let panes = Arc::new(RecordingListings::default());
    let server = InMemoryVolume::new("testnas").with_pane_patches(server_id(), Arc::clone(&panes) as _);
    let rig = Rig::on(server).await;
    let copy = rig.open(true).await;
    rig.somebody_saves(THEIRS);
    let shows_theirs = || {
        panes.changes().iter().any(|(_, folder, change)| {
            matches!(change, DirectoryChange::Modified(entry) if entry.size == Some(THEIRS.len() as u64))
                && &**folder == app_path!("/etc")
        })
    };
    assert!(!shows_theirs());
    rig.save_and_wait(&copy, MINE).await;
    rig.until("it asks", |rig| conflict(rig).is_some()).await;
    rig.until("the pane shows theirs", |_| shows_theirs()).await;
}

#[tokio::test]
async fn taking_the_servers_version_moves_mine_to_the_trash() {
    let rig = Rig::new().await;
    let copy = rig.open(true).await;
    rig.somebody_saves(THEIRS);
    rig.save_and_wait(&copy, MINE).await;
    rig.until("it asks", |rig| conflict(rig).is_some()).await;
    let conflict = Ticket(conflict(&rig).expect("a conflict"));
    let answer = ConflictAnswer::UseServers;
    act(&rig, Action::ResolveConflict { conflict, answer });
    rig.until("theirs is here", |_| {
        std::fs::read(&copy).is_ok_and(|held| held == THEIRS)
    })
    .await;
    assert_eq!(rig.trashed(), [MINE]);
}

/// Fetching the server's version takes a while, and the editor saves meanwhile.
#[tokio::test]
async fn a_save_while_the_servers_version_is_on_its_way_stays_and_asks_again() {
    let slow = InMemoryVolume::new("testnas").with_read_chunk_delay(Duration::from_millis(400));
    let rig = Rig::on(slow).await;
    let copy = rig.open(true).await;
    rig.somebody_saves(THEIRS);
    rig.save_and_wait(&copy, MINE).await;
    rig.until("it asks", |rig| conflict(rig).is_some()).await;
    let conflict = || Ticket(conflict(&rig).expect("a conflict"));
    let (first, answer) = (conflict(), ConflictAnswer::UseServers);
    act(
        &rig,
        Action::ResolveConflict {
            conflict: first,
            answer,
        },
    );
    rig.until("it fetches", |rig| rig.status() == Some(RemoteEditStatus::Reloading))
        .await;
    // No word from the watcher yet.
    std::fs::write(&copy, b"late\n").expect("saved");
    rig.until("it's over", |rig| rig.status() != Some(RemoteEditStatus::Reloading))
        .await;
    assert_eq!(conflict(), first, "the same question");
    assert_eq!(std::fs::read(&copy).expect("reads"), b"late\n");
    assert!(rig.trashed().is_empty());
}

#[tokio::test]
async fn an_edit_of_a_file_gone_from_the_server_goes_up_as_a_copy() {
    let rig = Rig::new().await;
    let now = rig.server().read_attributes(file()).await.expect("reads");
    let runs = AttributeState {
        mode: Some(0o755),
        ..now
    };
    rig.server().write_attributes(file(), &runs).await.expect("chmod");
    let copy = rig.open(true).await;
    rig.server().delete(file()).await.expect("deleted");
    rig.save_and_wait(&copy, MINE).await;
    rig.until("it says so", |rig| {
        matches!(rig.status(), Some(RemoteEditStatus::Refused { .. }))
    })
    .await;
    act(&rig, Action::SaveAsNewFile);
    rig.until("mine is up", is_saved).await;
    let beside = app_path!("/etc/site (my edit).conf");
    assert_eq!(rig.on_server(beside).await.as_deref(), Some(MINE));
    let wears = rig.server().read_attributes(beside).await.expect("reads");
    assert_eq!(wears.mode, Some(0o755), "what the file was when it was opened");
}

/// On a share that can't keep the file as private as it is, and on an object store: the copy lands,
/// and its row says to look at who can open it.
#[tokio::test]
async fn a_copy_saved_after_a_refusal_over_access_says_to_check_who_can_open_it() {
    let share = InMemoryVolume::new("testnas");
    let store = InMemoryVolume::new("testnas").with_whole_publish();
    for server in [share, store] {
        let rig = Rig::on(server.with_access(SavedAccess::WouldChange)).await;
        let copy = rig.open(true).await;
        rig.save_and_wait(&copy, MINE).await;
        rig.until("it's refused", |rig| {
            matches!(rig.status(), Some(RemoteEditStatus::Refused { .. }))
        })
        .await;
        assert!(!rig.row().expect("a row").attributes_unsure);
        act(&rig, Action::SaveAsNewFile);
        rig.until("mine is up", is_saved).await;
        assert!(rig.row().expect("a row").attributes_unsure);
    }
}

#[tokio::test]
async fn a_save_made_offline_goes_up_by_itself_once_the_server_is_back() {
    let rig = Rig::new().await;
    let copy = rig.open(true).await;
    rig.go_offline();
    rig.save_and_wait(&copy, MINE).await;
    rig.until("it waits", |rig| rig.status() == Some(RemoteEditStatus::Waiting))
        .await;
    rig.come_back();
    rig.until_on_server(MINE).await;
}

// ── The next launch ─────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn an_edit_saved_while_cmdr_was_closed_is_kept_and_never_sent_unasked() {
    let mut rig = Rig::new().await;
    let copy = rig.open(true).await;
    rig.host.close();
    std::fs::write(&copy, MINE).expect("saved");
    rig.relaunch().await;
    rig.until("it says so", |rig| {
        is_kept(rig, RemoteEditUnsentReason::KeptFromLastRun)
    })
    .await;
    rig.quiet_second().await;
    assert_eq!(rig.on_server(file()).await.as_deref(), Some(ORIGINAL));
    act(&rig, Action::UploadNow);
    rig.until_on_server(MINE).await;
}

#[tokio::test]
async fn an_unchanged_copy_sleeps_unlisted_and_its_next_save_goes_up() {
    let mut rig = Rig::new().await;
    let copy = rig.open(true).await;
    rig.relaunch().await;
    rig.quiet_second().await;
    assert_eq!(rig.row(), None);
    assert!(!rig.is_awake());
    rig.save_and_wait(&copy, MINE).await;
    rig.until_on_server(MINE).await;
}

#[tokio::test]
async fn a_copy_nobody_saves_in_for_three_days_goes() {
    let mut rig = Rig::new().await;
    rig.open(true).await;
    rig.relaunch().await;
    rig.quiet_second().await;
    rig.until("the copy is read", Rig::is_all_read_and_sent).await;
    assert_eq!(rig.session_folders(), 1);
    // The housekeeping wakes every hour at the latest, and looks at the date.
    rig.until("the housekeeping sleeps", |rig| {
        !rig.host.sessions.lock_ignore_poison().live.is_empty()
    })
    .await;
    rig.advance(Duration::from_secs(3 * 24 * 3_600));
    rig.host.chores_moved();
    rig.until("it's gone", |rig| rig.session_folders() == 0).await;
    assert!(rig.trashed().is_empty(), "nothing in it was an edit");
}

#[tokio::test]
async fn files_without_a_session_are_shown_and_go_to_the_trash_when_asked() {
    let mut rig = Rig::new().await;
    let copy = rig.open(true).await;
    rig.host.close();
    std::fs::write(&copy, MINE).expect("saved");
    let session = copy.parent().and_then(|dir| dir.parent()).expect("a folder");
    std::fs::remove_file(session.join("record.json")).expect("removed");
    rig.relaunch().await;
    let orphans = rig.host.list().orphans;
    assert_eq!(orphans.len(), 1, "{orphans:?}");
    assert_eq!(orphans[0].file_name, "site.conf");
    let id = orphans[0].orphan_id.clone().try_into().expect("an id");
    let host = Arc::clone(&rig.host);
    let trashed = tokio::task::spawn_blocking(move || host.trash_orphan(&id)).await;
    assert_eq!(trashed.expect("ran"), Ok(()));
    assert_eq!(rig.trashed(), [MINE]);
    assert!(rig.host.list().orphans.is_empty());
}

#[tokio::test]
async fn a_download_a_crash_cut_off_leaves_nothing() {
    let slow = InMemoryVolume::new("testnas").with_read_chunk_delay(Duration::from_secs(600));
    let mut rig = Rig::on(slow).await;
    rig.ask(true).await;
    rig.until("it downloads", |rig| rig.session_folders() == 1).await;
    rig.until("its record is there", |rig| {
        let folder = cmdr_fs::dir_read::read_dir(rig.dir.join("sessions"))
            .expect("sessions")
            .next();
        folder.is_some_and(|folder| folder.expect("a folder").path().join("record.json").exists())
    })
    .await;
    rig.relaunch().await;
    rig.until("it's cleared", |rig| rig.session_folders() == 0).await;
}

/// The disk filled up right after the download. An app that got the copy all the same would save into a
/// folder whose record says that nobody has seen it.
#[cfg(unix)] // POSIX modes play the full disk
#[tokio::test]
async fn no_app_gets_a_copy_whose_record_couldnt_be_written() {
    let mut rig = Rig::new().await;
    rig.world.is_disk_full.store(true, Ordering::SeqCst);
    let handed = rig.ask(true).await;
    rig.until("it says why, or an app has it", |rig| {
        rig.why_not_opened().is_some() || !handed.lock_ignore_poison().is_empty()
    })
    .await;
    assert!(handed.lock_ignore_poison().is_empty());
    assert_eq!(rig.why_not_opened(), Some(RemoteEditNotOpened::Unreadable));

    // Even the clearing failed here. The next launch can't know that nobody saw the copy, so it says so.
    rig.world.is_disk_full.store(false, Ordering::SeqCst);
    let folder = cmdr_fs::dir_read::read_dir(rig.dir.join("sessions"))
        .expect("sessions")
        .next();
    rig::allow_writing(&folder.expect("a folder").expect("an entry").path(), true);
    rig.relaunch().await;
    assert_eq!(rig.session_folders(), 1);
}

// ── Undo ────────────────────────────────────────────────────────────────────────────────────────

fn entry_id(rig: &Rig) -> OperationId {
    let sessions = rig.host.sessions.lock_ignore_poison();
    let live = sessions.live.values().next().expect("a session");
    OperationId::from_wire(live.session.log_entry().expect("an entry").as_str())
}

async fn edited(rig: &Rig) -> (std::path::PathBuf, OperationId) {
    let copy = rig.open(true).await;
    let entry = entry_id(rig);
    rig.save_and_wait(&copy, MINE).await;
    rig.until("it's saved", is_saved).await;
    (copy, entry)
}

#[tokio::test]
async fn a_rollback_from_the_log_takes_the_copy_along_and_the_next_save_goes_up() {
    let rig = Rig::new().await;
    let (copy, entry) = edited(&rig).await;
    let undo = rig
        .engine()
        .undo_edit(&entry, Initiator::User, None, Arc::new(CollectorEventSink::new()))
        .expect("it can be undone");
    assert!(undo.ended().await.expect("ends").landed.is_some());
    rig.until("the copy follows", |_| {
        std::fs::read(&copy).is_ok_and(|held| held == ORIGINAL)
    })
    .await;
    assert_eq!(rig.trashed(), [MINE], "what the copy held");
    rig.save(&copy, THEIRS);
    rig.quiet_until_on_server(THEIRS).await;
    assert_eq!(conflict(&rig), None);
    assert_ne!(entry_id(&rig), entry, "a new entry, with an undo of its own");
}

/// From the corner, the session puts the original back itself. The log has to say so, like after its own.
#[tokio::test]
async fn a_put_back_from_the_corner_shows_in_the_log_and_the_next_save_has_its_own_undo() {
    let rig = Rig::new().await;
    let (copy, entry) = edited(&rig).await;
    let state_of = |entry: &OperationId| {
        let conn = open_read_connection(rig.log.db()).expect("reads");
        let row = read_operation(&conn, entry).expect("reads").expect("an entry");
        row.rollback_state
    };
    act(&rig, Action::PutBackOriginal);
    rig.until("the copy follows", |_| {
        std::fs::read(&copy).is_ok_and(|held| held == ORIGINAL)
    })
    .await;
    assert_eq!(state_of(&entry), RollbackState::RolledBack);

    rig.save(&copy, THEIRS);
    rig.quiet_until_on_server(THEIRS).await;
    let next = entry_id(&rig);
    assert_ne!(next, entry);
    rig.until("it's saved", is_saved).await;
    assert_eq!(state_of(&next), RollbackState::Rollbackable);
    assert_eq!(state_of(&entry), RollbackState::RolledBack);
    act(&rig, Action::PutBackOriginal);
    rig.until_on_server(ORIGINAL).await;
}

/// The put-back's own question has the copy checked right before, which counts as a touch.
#[tokio::test]
async fn a_rollback_from_the_log_takes_along_a_copy_touched_a_moment_ago() {
    let rig = Rig::new().await;
    let (copy, entry) = edited(&rig).await;
    rig.touch(&copy);
    rig.until("the touch is heard", |rig| rig.is_touched()).await;
    let undo = rig
        .engine()
        .undo_edit(&entry, Initiator::User, None, Arc::new(CollectorEventSink::new()))
        .expect("it can be undone");
    assert!(undo.ended().await.expect("ends").landed.is_some());
    rig.until("the copy follows", |_| {
        std::fs::read(&copy).is_ok_and(|held| held == ORIGINAL)
    })
    .await;
    assert_eq!(rig.unsent().await, 0);
}

#[tokio::test]
async fn a_rollback_from_the_log_leaves_an_unsent_edit_alone() {
    let rig = Rig::new().await;
    let (copy, entry) = edited(&rig).await;
    act(&rig, Action::SetAutoUpload(false));
    rig.save_and_wait(&copy, THEIRS).await;
    rig.until("it's unsent", |rig| is_kept(rig, RemoteEditUnsentReason::Manual))
        .await;
    let undo = rig
        .engine()
        .undo_edit(&entry, Initiator::User, None, Arc::new(CollectorEventSink::new()))
        .expect("it can be undone");
    assert!(undo.ended().await.expect("ends").landed.is_some());
    rig.until("the row says it's kept", |rig| {
        is_kept(rig, RemoteEditUnsentReason::KeptForLater)
    })
    .await;
    assert_eq!(std::fs::read(&copy).expect("reads"), THEIRS);
    assert_eq!(rig.on_server(file()).await.as_deref(), Some(ORIGINAL));
}

#[tokio::test]
async fn an_ended_edit_can_still_be_taken_back_and_a_changed_file_asks_again() {
    let rig = Rig::new().await;
    edited(&rig).await;
    let session_id = rig.session_id().as_str().to_owned();
    act(&rig, Action::Stop(StopHow::UploadFirst));
    rig.until("it stops", |rig| rig.row().is_none() && rig.session_folders() == 0)
        .await;
    let target = PutBackTarget::Session { session_id };
    let check = rig.put_backs.prepare(&rig.host, target).await.expect("it can go back");
    assert_eq!((check.changed, check.has_unsent), (None, false));
    rig.somebody_saves(THEIRS);
    let events = || Arc::new(CollectorEventSink::new());
    let again = match rig.put_backs.confirm(&rig.host, &check.check_id, events()).await {
        Ok(PutBackOutcome::ChangedAgain { check }) => check,
        other => panic!("it should ask again: {other:?}"),
    };
    assert_eq!(rig.on_server(file()).await.as_deref(), Some(THEIRS));
    assert!(again.changed.is_some());
    let done = rig.put_backs.confirm(&rig.host, &again.check_id, events()).await;
    assert_eq!(done, Ok(PutBackOutcome::Done));
    assert_eq!(rig.on_server(file()).await.as_deref(), Some(ORIGINAL));
}

#[tokio::test]
async fn a_save_while_the_put_back_question_is_up_asks_again() {
    let rig = Rig::new().await;
    let (copy, _) = edited(&rig).await;
    act(&rig, Action::SetAutoUpload(false));
    let session_id = rig.session_id().as_str().to_owned();
    let target = PutBackTarget::Session { session_id };
    let check = rig.put_backs.prepare(&rig.host, target).await.expect("it can go back");
    assert!(!check.has_unsent, "so the question says nothing of the Trash");
    rig.quiet_second().await; // the check counts as a touch
    rig.all_heard().await;
    rig.save_and_wait(&copy, THEIRS).await;
    rig.until("it's unsent", |rig| is_kept(rig, RemoteEditUnsentReason::Manual))
        .await;
    let events = || Arc::new(CollectorEventSink::new());
    let again = match rig.put_backs.confirm(&rig.host, &check.check_id, events()).await {
        Ok(PutBackOutcome::ChangedAgain { check }) => check,
        other => panic!("it should ask again: {other:?}"),
    };
    assert!(again.has_unsent);
    assert!(rig.trashed().is_empty());
    let done = rig.put_backs.confirm(&rig.host, &again.check_id, events()).await;
    assert_eq!(done, Ok(PutBackOutcome::Started));
    rig.until("the copy follows", |_| {
        std::fs::read(&copy).is_ok_and(|held| held == ORIGINAL)
    })
    .await;
    assert_eq!(rig.trashed(), [THEIRS]);
}

/// "Upload and stop": the row that says to look at who can open the file goes with the edit.
#[tokio::test]
async fn an_edit_that_ends_with_an_unsure_save_says_so_on_its_way_out() {
    let said = |rig: &Rig| {
        let news = rig.world.news.lock_ignore_poison();
        let unsure = news.iter().filter_map(|news| match news {
            News::LastSaveUnsure(notice) => Some(notice.clone()),
            _ => None,
        });
        unsure.collect::<Vec<_>>()
    };
    for access in [SavedAccess::Unsure, SavedAccess::Kept] {
        let rig = Rig::on(InMemoryVolume::new("testnas").with_access(access)).await;
        rig.set(|settings| settings.upload_on_save = false);
        let copy = rig.open(true).await;
        rig.save_and_wait(&copy, MINE).await;
        rig.until("it's unsent", |rig| is_kept(rig, RemoteEditUnsentReason::Manual))
            .await;
        act(&rig, Action::Stop(StopHow::UploadFirst));
        rig.until("it stops", |rig| rig.row().is_none() && rig.session_folders() == 0)
            .await;
        let unsure = LeftoversKeptEvent::attributes_unsure("testnas".to_owned(), "site.conf".to_owned());
        match access {
            SavedAccess::Unsure => assert_eq!(said(&rig), [unsure]),
            _ => assert_eq!(said(&rig), []),
        }
    }
}

#[tokio::test]
async fn an_original_past_its_hours_goes_and_its_entry_says_why() {
    let rig = Rig::new().await;
    let (_, entry) = edited(&rig).await;
    act(&rig, Action::Stop(StopHow::UploadFirst));
    rig.until("it stops", |rig| rig.row().is_none() && rig.session_folders() == 0)
        .await;
    let has_started = |rig: &Rig| {
        rig.dir
            .join("originals")
            .join(format!("{}.ended", entry.as_str()))
            .exists()
    };
    rig.until("its last hours start", has_started).await;
    rig.advance(Duration::from_secs(4 * 3_600));
    rig.host.chores_moved();
    let reason = |rig: &Rig| {
        let conn = open_read_connection(rig.log.db()).expect("reads");
        let row = read_operation(&conn, &entry).expect("reads").expect("an entry");
        (row.rollback_state == RollbackState::NotRollbackable)
            .then_some(row.not_rollbackable_reason)
            .flatten()
    };
    rig.until("the entry says so", |rig| {
        reason(rig) == Some(NotRollbackableReason::OriginalNoLongerKept)
    })
    .await;
}

// ── Quitting ────────────────────────────────────────────────────────────────────────────────────

async fn quit_with(rig: &Rig, answer: QuitAnswer) {
    let host = Arc::clone(&rig.host);
    tokio::task::spawn_blocking(move || host.quitting(answer))
        .await
        .expect("it answers");
}

#[tokio::test]
async fn upload_and_quit_is_busy_until_the_edit_is_up() {
    let rig = Rig::new().await;
    rig.set(|settings| settings.upload_on_save = false);
    let copy = rig.open(true).await;
    rig.save_and_wait(&copy, MINE).await;
    rig.until("it's unsent", |rig| is_kept(rig, RemoteEditUnsentReason::Manual))
        .await;
    assert_eq!(
        super::snapshot::unsent(&rig.host.sessions.lock_ignore_poison(), &*rig.world).len(),
        1
    );
    quit_with(&rig, QuitAnswer::UploadAndQuit).await;
    rig.until("nothing is on its way any more", |rig| !rig.host.is_busy())
        .await;
    assert_eq!(rig.on_server(file()).await.as_deref(), Some(MINE));
}

/// A session in the middle of something slow hears of the quit late. Until then nothing says that its edit
/// is on its way, and the quit must not take that for "all done".
#[tokio::test]
async fn upload_and_quit_waits_for_a_session_that_hasnt_heard() {
    let rig = Rig::new().await;
    rig.set(|settings| settings.upload_on_save = false);
    let copy = rig.open(true).await;
    rig.save_and_wait(&copy, MINE).await;
    rig.until("it's unsent", |rig| is_kept(rig, RemoteEditUnsentReason::Manual))
        .await;
    rig.stall(true);
    // Comes back in half a second either way, and the gate has a deadline of its own (`quit::UPLOADS`).
    quit_with(&rig, QuitAnswer::UploadAndQuit).await;
    let was_busy = rig.host.is_busy();
    rig.stall(false);
    assert!(was_busy, "it hasn't even heard");
    rig.until("nothing is on its way any more", |rig| !rig.host.is_busy())
        .await;
    assert_eq!(rig.on_server(file()).await.as_deref(), Some(MINE));
}

/// Whether this OS can tell that nobody wrote to a file.
fn has_stamp(copy: &Path) -> bool {
    let metadata = cmdr_fs::disk::symlink_metadata(copy).expect("it's there");
    super::platform::stamp(&metadata).is_some()
}

#[tokio::test]
async fn cmdrs_own_look_at_a_copy_is_no_touch() {
    let rig = Rig::new().await;
    let copy = rig.open(true).await;
    // The disk's dates are real, and only one that's a while ago rules a later write out.
    rig.catch_up_with_the_disk();
    rig.touch(&copy);
    rig.quiet_second().await;
    rig.until("the copy is read", |rig| !rig.is_touched()).await;
    // As macOS reports the snapshot that was made from it, so there it's dropped. Elsewhere nothing proves that
    // it's no save, so it's read, and claims no edit.
    rig.touch(&copy);
    rig.all_heard().await;
    assert_eq!(rig.is_touched(), !cfg!(target_os = "macos"));
    assert_eq!(rig.unsent().await, 0);
    rig.save(&copy, MINE);
    rig.quiet_until_on_server(MINE).await;
}

/// The copy was a moment old when the read began, and a minute old once it was over. A write in that first
/// moment may have left the same dates.
#[tokio::test]
async fn a_slow_read_doesnt_make_a_fresh_copy_an_old_one() {
    let rig = Rig::new().await;
    let copy = rig.open(true).await;
    rig.go_to_just_before(&copy);
    let session = copy.parent().and_then(|folder| folder.parent()).expect("a folder");
    *rig.world.slow_until_in.lock_ignore_poison() = Some(session.join("outgoing"));
    rig.touch(&copy);
    rig.quiet_second().await;
    rig.until("the copy is read, slowly", |rig| {
        !rig.is_touched() && rig.world.slow_until_in.lock_ignore_poison().is_none()
    })
    .await;
    rig.touch(&copy);
    rig.all_heard().await;
    assert!(rig.is_touched(), "it has to be read again");
}

/// The quit comes while the watcher still gathers its events.
#[tokio::test]
async fn a_save_no_watcher_has_told_of_counts_at_the_quit() {
    let rig = Rig::new().await;
    let copy = rig.open(true).await;
    assert_eq!(rig.unsent().await, 0, "it was only opened");
    std::fs::write(&copy, MINE).expect("saved");
    assert_eq!(rig.unsent().await, 1);
    assert_eq!(
        rig.on_server(file()).await.as_deref(),
        Some(ORIGINAL),
        "the app may still be writing, so it goes up after the quiet second"
    );
    rig.quiet_until_on_server(MINE).await;
}

/// A copy too big to read in time may hold a save. Where its stamp says it's the one last read, nobody reads it.
#[tokio::test]
async fn a_copy_the_quit_cant_check_in_time_counts() {
    let rig = Rig::new().await;
    let copy = rig.open(true).await;
    rig.catch_up_with_the_disk();
    rig.touch(&copy);
    rig.quiet_second().await;
    rig.until("the copy is read", |rig| !rig.is_touched()).await;
    rig.all_heard().await;
    let has_stamp = has_stamp(&copy);
    rig.stall(true);
    let without_a_save = rig.unsent().await;
    std::fs::write(&copy, MINE).expect("saved");
    let with_a_save = rig.unsent().await;
    rig.stall(false);
    assert_eq!((without_a_save, with_a_save), (usize::from(!has_stamp), 1));
    rig.all_heard().await;
    assert_eq!(rig.unsent().await, 1);
}

#[tokio::test]
async fn a_touch_claims_no_edit_and_a_save_right_before_the_question_counts() {
    let rig = Rig::new().await;
    let (copy, _) = edited(&rig).await;
    act(&rig, Action::SetAutoUpload(false));
    rig.touch(&copy);
    rig.until("it's touched", |rig| rig.is_touched()).await;
    let row = rig.row().expect("a row");
    assert!(
        !row.has_unsent && matches!(row.status, RemoteEditStatus::Saved { .. }),
        "{row:?}"
    );
    let session_id = rig.session_id().as_str().to_owned();
    let target = || PutBackTarget::Session {
        session_id: session_id.clone(),
    };
    let check = rig
        .put_backs
        .prepare(&rig.host, target())
        .await
        .expect("it can go back");
    assert!(!check.has_unsent, "nothing goes to the Trash");
    assert_eq!(rig.unsent().await, 0);

    rig.save(&copy, THEIRS);
    rig.until("it's touched", |rig| rig.is_touched()).await;
    let check = rig
        .put_backs
        .prepare(&rig.host, target())
        .await
        .expect("it can go back");
    assert!(check.has_unsent, "read before the quiet second is over");
    assert_eq!(rig.unsent().await, 1);
}

#[tokio::test]
async fn an_edit_kept_at_the_quit_is_there_at_the_next_launch() {
    let mut rig = Rig::new().await;
    let copy = rig.open(true).await;
    rig.save(&copy, MINE);
    rig.until("the save is seen", |rig| rig.is_touched()).await;
    quit_with(&rig, QuitAnswer::KeepForLater).await;
    rig.relaunch().await;
    rig.until("it says so", |rig| {
        is_kept(rig, RemoteEditUnsentReason::KeptFromLastRun)
    })
    .await;
    assert_eq!(std::fs::read(&copy).expect("reads"), MINE);
    assert_eq!(rig.on_server(file()).await.as_deref(), Some(ORIGINAL));
}
