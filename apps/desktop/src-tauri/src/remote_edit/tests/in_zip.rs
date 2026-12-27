//! Files inside a zip on a server, edited and saved back: what the zip holds afterwards, and what the
//! list says.

use std::io::{Cursor, Read as _, Write as _};

use cmdr_archive::mutator::{self, AddEntry, AddSource, Changeset, NoHooks};
use cmdr_fs::app_path;
use cmdr_fs::app_path::AppPath;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::volume::Volume as _;
use cmdr_operation_log::types::{Initiator, OperationId};
use cmdr_operations::testing::CollectorEventSink;
use cmdr_remote_edit::{Action, ConflictAnswer, Ticket};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use super::super::wire::{
    PutBackOutcome, PutBackTarget, RemoteEdit, RemoteEditNotOpened, RemoteEditRefusal, RemoteEditStatus,
};
use super::rig::Rig;
use super::{MINE, THEIRS, act, conflict, is_saved};
use crate::test_support::TestDir;

const OLD: &[u8] = b"<h1>Hi</h1>";

fn zip_at() -> &'static AppPath {
    app_path!("/etc/site.zip")
}

fn index() -> &'static AppPath {
    app_path!("/etc/site.zip/www/index.html")
}

fn other() -> &'static AppPath {
    app_path!("/etc/site.zip/robots.txt")
}

fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    let mut writer = ZipWriter::new(&mut bytes);
    for (name, content) in files {
        writer.start_file(*name, SimpleFileOptions::default()).expect("start");
        writer.write_all(content).expect("write");
    }
    writer.finish().expect("finish");
    bytes.into_inner()
}

async fn with_a_zip() -> Rig {
    let rig = Rig::new().await;
    let zip = zip_of(&[("www/index.html", OLD), ("robots.txt", b"old"), ("last.txt", b"last")]);
    rig.put_zip(zip_at(), &zip).await;
    rig
}

async fn held(rig: &Rig, name: &str) -> Vec<u8> {
    let zip = rig.on_server(zip_at()).await.expect("the zip is there");
    let mut zip = ZipArchive::new(Cursor::new(zip)).expect("a whole zip");
    let mut content = Vec::new();
    let mut entry = zip.by_name(name).expect("the file is there");
    entry.read_to_end(&mut content).expect("reads");
    content
}

/// Somebody else saves `name` in the zip.
async fn somebody_saves(rig: &Rig, name: &str) {
    let dir = TestDir::new("remote-edit-zip");
    let at = dir.join("a.zip");
    std::fs::write(&at, rig.on_server(zip_at()).await.expect("there")).expect("written");
    let changes = Changeset {
        adds: vec![AddEntry {
            inner_path: name.to_owned(),
            source: AddSource::Bytes(THEIRS.to_vec()),
        }],
        replaced_files: vec![name.to_owned()],
        ..Changeset::default()
    };
    mutator::apply(&at, &changes, &NoHooks).expect("saved");
    let bytes = std::fs::read(&at).expect("reads");
    rig.server().replace_file_from_outside(zip_at(), bytes, 7);
}

fn rows(rig: &Rig) -> Vec<RemoteEdit> {
    rig.host.list().sessions
}

#[tokio::test]
async fn a_save_goes_back_into_the_zip_and_the_row_names_the_zip() {
    let rig = with_a_zip().await;
    let copy = rig.open_at(index(), true).await;
    assert_eq!(copy.file_name().and_then(|name| name.to_str()), Some("index.html"));
    assert_eq!(std::fs::read(&copy).expect("reads"), OLD);
    assert_eq!(rig.row().and_then(|row| row.server_name).as_deref(), Some("site.zip"));
    for content in [MINE, b"and again"] {
        rig.save_and_wait(&copy, content).await;
        rig.until("it's saved", |rig| {
            is_saved(rig) && rig.row().is_some_and(|row| !row.has_unsent)
        })
        .await;
        assert_eq!(held(&rig, "www/index.html").await, content);
    }
    assert_eq!(held(&rig, "robots.txt").await, b"old");
    assert_eq!(held(&rig, "last.txt").await, b"last");
}

/// Neither save is somebody else's change to the other, however they interleave, and nor is a change to
/// a third file.
#[tokio::test]
async fn two_files_of_one_zip_dont_conflict() {
    let rig = with_a_zip().await;
    let (one, two) = (rig.open_at(index(), true).await, rig.open_at(other(), true).await);
    somebody_saves(&rig, "last.txt").await;
    for round in 0..3 {
        let (first, second) = (format!("index {round}"), format!("robots {round}"));
        rig.save(&one, first.as_bytes());
        rig.save_and_wait(&two, second.as_bytes()).await;
        rig.until("both are saved", |rig| {
            let is_saved = |row: &RemoteEdit| matches!(row.status, RemoteEditStatus::Saved { .. }) && !row.has_unsent;
            rig.advance(std::time::Duration::from_millis(100));
            rows(rig).len() == 2 && rows(rig).iter().all(is_saved)
        })
        .await;
        assert_eq!(held(&rig, "www/index.html").await, first.as_bytes());
        assert_eq!(held(&rig, "robots.txt").await, second.as_bytes());
    }
    assert_eq!(held(&rig, "last.txt").await, THEIRS);
}

#[tokio::test]
async fn a_file_somebody_changed_in_the_zip_is_asked_about() {
    for (answer, name, content) in [
        (ConflictAnswer::ReplaceServers, "www/index.html", MINE),
        (ConflictAnswer::UseServers, "www/index.html", THEIRS),
        (ConflictAnswer::SaveMineAsCopy, "www/index (my edit).html", MINE),
    ] {
        let rig = with_a_zip().await;
        let copy = rig.open_at(index(), true).await;
        somebody_saves(&rig, "www/index.html").await;
        rig.save_and_wait(&copy, MINE).await;
        rig.until("it asks", |rig| conflict(rig).is_some()).await;
        assert_eq!(held(&rig, "www/index.html").await, THEIRS, "nothing was replaced");
        let conflict = Ticket(conflict(&rig).expect("a conflict"));
        act(&rig, Action::ResolveConflict { conflict, answer });
        rig.until("it's settled", |rig| {
            rig.advance(std::time::Duration::from_millis(100)); // a copy that was replaced settles too
            rig.row().is_some_and(|row| !row.has_unsent)
        })
        .await;
        assert_eq!(held(&rig, name).await, content, "{answer:?}");
        let on_disk = std::fs::read(&copy).expect("reads");
        assert_eq!(on_disk, content, "{answer:?}: the person's app has the same");
    }
}

#[tokio::test]
async fn a_password_protected_file_stays_closed_and_says_why() {
    use cmdr_archive::test_fixtures::{build_aes_zip, encrypted_entry, plain_entry};
    let rig = Rig::new().await;
    let files = [encrypted_entry("www/index.html", OLD), plain_entry("robots.txt", "old")];
    rig.put_zip(zip_at(), &build_aes_zip(&files, "hunter2", zip::AesMode::Aes256))
        .await;
    let handed = rig.ask_for(index(), true).await;
    rig.until("it says why", |rig| rig.why_not_opened().is_some()).await;
    assert_eq!(rig.why_not_opened(), Some(RemoteEditNotOpened::PasswordProtected));
    assert!(handed.lock_ignore_poison().is_empty());
    rig.until("nothing is left", |rig| rig.session_folders() == 0).await;
    // The one beside it has no password, and opens.
    rig.open_at(other(), true).await;
}

/// The zip is moved away and back: the edit waits, safe, and goes in once it's there.
#[tokio::test]
async fn a_zip_thats_gone_keeps_the_edit_here() {
    let rig = with_a_zip().await;
    let copy = rig.open_at(index(), true).await;
    let zip = rig.on_server(zip_at()).await.expect("there");
    rig.server().delete(zip_at()).await.expect("moved away");
    rig.save_and_wait(&copy, MINE).await;
    let is_refused = |rig: &Rig| {
        let why = RemoteEditRefusal::ZipGone;
        rig.status() == Some(RemoteEditStatus::Refused { why })
    };
    rig.until("it says so", is_refused).await;
    assert_eq!(std::fs::read(&copy).expect("reads"), MINE);
    assert!(rig.trashed().is_empty());

    rig.server().create_file(zip_at(), &zip).await.expect("back");
    act(&rig, Action::UploadNow);
    rig.until("it's saved", is_saved).await;
    assert_eq!(held(&rig, "www/index.html").await, MINE);
}

#[tokio::test]
async fn a_save_waits_for_the_zips_server() {
    let rig = with_a_zip().await;
    let copy = rig.open_at(index(), true).await;
    rig.go_offline();
    rig.save_and_wait(&copy, MINE).await;
    rig.until("it waits", |rig| rig.status() == Some(RemoteEditStatus::Waiting))
        .await;
    assert_eq!(rig.row().and_then(|row| row.server_name).as_deref(), Some("site.zip"));
    rig.come_back();
    rig.until("it's saved", is_saved).await;
    assert_eq!(held(&rig, "www/index.html").await, MINE);
}

/// From the list, and from the operation log after the editing stopped.
#[tokio::test]
async fn the_original_goes_back_into_the_zip() {
    for from_the_log in [false, true] {
        let rig = with_a_zip().await;
        let copy = rig.open_at(index(), true).await;
        rig.save_and_wait(&copy, MINE).await;
        rig.until("it's saved", is_saved).await;
        somebody_saves(&rig, "robots.txt").await;
        let entry = {
            let sessions = rig.host.sessions.lock_ignore_poison();
            let live = sessions.live.values().next().expect("a session");
            OperationId::from_wire(live.session.log_entry().expect("an entry").as_str())
        };
        let events = std::sync::Arc::new(CollectorEventSink::new());
        if from_the_log {
            let undo = rig.engine().undo_edit(&entry, Initiator::User, None, events);
            let undone = undo.expect("it can be undone").ended().await.expect("it ends");
            assert!(undone.landed.is_some(), "{:?}", undone.report);
        } else {
            let session_id = rig.session_id().as_str().to_owned();
            let target = PutBackTarget::Session { session_id };
            let check = rig.put_backs.prepare(&rig.host, target).await.expect("it can go back");
            assert_eq!(check.changed, None, "another file's change isn't this one's");
            let done = rig.put_backs.confirm(&rig.host, &check.check_id, events).await;
            assert_eq!(done, Ok(PutBackOutcome::Started));
        }
        rig.until("the copy follows", |_| {
            std::fs::read(&copy).is_ok_and(|held| held == OLD)
        })
        .await;
        assert_eq!(held(&rig, "www/index.html").await, OLD);
        assert_eq!(held(&rig, "robots.txt").await, THEIRS);
    }
}
