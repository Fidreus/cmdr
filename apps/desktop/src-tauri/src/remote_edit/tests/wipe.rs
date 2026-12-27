//! "Delete all Cmdr data" takes the folder of working copies along, so what's asked before it is whether
//! anything in there may be somebody's only copy.

use std::time::Duration;

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::volume::InMemoryVolume;

use super::super::host::WipeHeld;
use super::super::{SESSIONS_DIR, let_go_for_wipe, starting};
use super::rig::{ORIGINAL, Rig, file};
use super::{MINE, RemoteEditStatus, THEIRS, is_kept, is_saved};
use crate::remote_edit::wire::RemoteEditUnsentReason;
use crate::test_support::TestDir;

#[tokio::test]
async fn a_save_the_watcher_hasnt_reported_holds_the_wipe_and_editing_goes_on() {
    let rig = Rig::new().await;
    let copy = rig.open(true).await;
    std::fs::write(&copy, MINE).expect("saved");
    assert_eq!(rig.let_go_for_wipe().await, Err(WipeHeld::Unsent(1)));
    assert_eq!(std::fs::read(&copy).expect("reads"), MINE);
    assert!(rig.trashed().is_empty());

    rig.until("the save goes up", is_saved).await;
    assert_eq!(rig.on_server(file()).await.as_deref(), Some(MINE));
    rig.save_and_wait(&copy, THEIRS).await;
    rig.until_on_server(THEIRS).await;
    assert_eq!(rig.open(true).await, copy, "and files open");
}

#[tokio::test]
async fn a_wipe_waits_for_the_launch_to_look_at_the_kept_copies() {
    let mut rig = Rig::new().await;
    let copy = rig.open(true).await;
    rig.host.close();
    std::fs::write(&copy, MINE).expect("saved");
    rig.restart_without_looking().await;
    let launch_later = async {
        // The housekeeping waits for the launch, and now the wipe does.
        rig.until("the wipe waits", |rig| rig.host.opens.receiver_count() >= 2)
            .await;
        let host = std::sync::Arc::clone(&rig.host);
        let launching = tokio::task::spawn_blocking(move || starting::launch(&host));
        launching.await.expect("it launches");
    };
    let (held, ()) = tokio::join!(rig.let_go_for_wipe(), launch_later);
    assert_eq!(held, Err(WipeHeld::Unsent(1)));
    rig.quiet_second().await;
    let is_from_last_run = |rig: &Rig| is_kept(rig, RemoteEditUnsentReason::KeptFromLastRun);
    rig.until("the row says so", is_from_last_run).await;
    assert_eq!(std::fs::read(&copy).expect("reads"), MINE);
}

/// The launch couldn't look into the folder, so no list shows it either.
#[cfg(unix)] // POSIX modes
#[tokio::test]
async fn a_folder_nobody_can_read_holds_the_wipe() {
    use std::os::unix::fs::PermissionsExt as _;

    let mut rig = Rig::new().await;
    let copy = rig.open(true).await;
    rig.host.close();
    std::fs::write(&copy, MINE).expect("saved");
    let session = copy.parent().and_then(|dir| dir.parent()).expect("a folder");
    let allow = |mode| std::fs::set_permissions(session, std::fs::Permissions::from_mode(mode)).expect("permissions");
    allow(0o000);
    rig.relaunch().await;
    let answer = rig.let_go_for_wipe().await;
    allow(0o700);
    assert_eq!(answer, Err(WipeHeld::Left(rig.dir.join("sessions"))));
    assert_eq!(std::fs::read(&copy).expect("reads"), MINE);
}

#[test]
fn with_editing_off_whatever_an_earlier_run_left_holds_the_wipe() {
    let dir = TestDir::new("remote-edit-wipe-off");
    assert_eq!(let_go_for_wipe(None, &dir), Ok(()));
    let sessions = dir.join(SESSIONS_DIR);
    std::fs::create_dir(&sessions).expect("a folder");
    std::fs::write(sessions.join(".DS_Store"), "junk").expect("written");
    assert_eq!(let_go_for_wipe(None, &dir), Ok(()));
    std::fs::create_dir(sessions.join("some-session")).expect("a folder");
    assert_eq!(let_go_for_wipe(None, &dir), Err(WipeHeld::Left(sessions)));
}

#[tokio::test]
async fn a_wipe_with_nothing_unsent_ends_every_session() {
    let mut rig = Rig::new().await;
    rig.open(true).await;
    rig.relaunch().await;
    rig.quiet_second().await;
    let copy = rig.open(true).await;
    assert_eq!(std::fs::read(copy).expect("reads"), ORIGINAL);
    assert_eq!(rig.let_go_for_wipe().await, Ok(()));
    assert_eq!(rig.session_folders(), 0);
    assert!(rig.trashed().is_empty());
    // Nothing opens any more: the data folder is about to go.
    let handed = rig.ask(true).await;
    assert!(rig.host.sessions.lock_ignore_poison().live.is_empty());
    assert!(handed.lock_ignore_poison().is_empty());
}

#[tokio::test]
async fn a_download_holds_no_wipe() {
    let slow = InMemoryVolume::new("testnas").with_read_chunk_delay(Duration::from_secs(600));
    let rig = Rig::on(slow).await;
    rig.ask(true).await;
    rig.until("it downloads", |rig| {
        matches!(rig.status(), Some(RemoteEditStatus::Opening { .. }))
    })
    .await;
    assert_eq!(rig.let_go_for_wipe().await, Ok(()));
    assert_eq!(rig.session_folders(), 0);
}

#[tokio::test]
async fn a_session_that_doesnt_answer_holds_the_wipe() {
    let rig = Rig::new().await;
    rig.open(true).await;
    rig.stall(true);
    let answer = rig.let_go_within(Duration::from_millis(300)).await;
    rig.stall(false);
    assert_eq!(answer, Err(WipeHeld::Unsent(1)));
    assert_eq!(rig.session_folders(), 1);
}
