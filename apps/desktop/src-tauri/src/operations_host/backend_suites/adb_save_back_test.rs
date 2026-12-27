//! A phone's file edited in the person's own app, saved back over ADB through the app's own
//! engine and device wiring, against `cmdr_adb::testing::FakeAdbServer`.
//!
//! The fake keeps every mode it's sent, like `/data/local/tmp`. A real phone's shared storage
//! serves one mode for all of its files, which no cell here can stand in for.

use std::sync::atomic::{AtomicBool, Ordering};

use cmdr_adb::testing::{FakeAdbServer, FakeTree};
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::metadata::AttributeState;
use cmdr_fs::staging::STAGING_TEMP_MARKER;
use cmdr_operations::SaveProgress;

use super::adb_transfer_test::{DialedPhone, dialed_phone_with};
use super::network_save_back_test_support::{
    ORIGINAL, SaveSession, a_cancel_mid_upload_leaves_the_file_alone, a_file_changed_meanwhile_stays, landed,
    put_a_zip, saves_into_a_zip_land, saves_land_one_after_another,
};
use super::network_transfer_test_support::self_describing_bytes;
use crate::volume_registry::get_volume_manager;

async fn session(phone: &DialedPhone, what: &str) -> SaveSession {
    let volume = std::sync::Arc::clone(&phone.volume);
    assert!(volume.opens_by_working_copy());
    SaveSession::new(volume, phone.volume_id.clone(), phone.dir.clone(), what).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn adb_saves_land_one_after_another() {
    let phone = dialed_phone_with("SAVEBACK01", "save-back", FakeTree::new()).await;
    let session = session(&phone, "adb-save-back").await;
    saves_land_one_after_another(&session).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn adb_a_file_changed_meanwhile_stays() {
    let phone = dialed_phone_with("SAVEBACK02", "save-changed", FakeTree::new()).await;
    let session = session(&phone, "adb-save-changed").await;
    a_file_changed_meanwhile_stays(&session, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn adb_a_cancel_mid_upload_leaves_the_file_alone() {
    let phone = dialed_phone_with("SAVEBACK03", "save-cancel", FakeTree::new()).await;
    let session = session(&phone, "adb-save-cancel").await;
    a_cancel_mid_upload_leaves_the_file_alone(&session).await;
}

/// Exactly: not folded under this computer's umask, and never the working copy's 0600.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn adb_a_save_keeps_the_files_mode() {
    let phone = dialed_phone_with("SAVEBACK04", "save-mode", FakeTree::new()).await;
    let session = session(&phone, "adb-save-mode").await;
    let at = session.at("site.conf");
    for mode in [0o664, 0o600, 0o755, 0o666] {
        let now = session.server.read_attributes(&at).await.expect("reads");
        let to = AttributeState {
            mode: Some(mode),
            ..now
        };
        session.server.write_attributes(&at, &to).await.expect("chmod");

        let save = session.save("site.conf", b"edited", session.look("site.conf").await);
        assert!(!landed(save.await).mode_changed);

        let kept = session.server.read_attributes(&at).await.expect("reads");
        assert_eq!(kept.mode, Some(mode), "{mode:o}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn adb_saves_into_a_zip_land() {
    let phone = dialed_phone_with("SAVEBACK08", "save-zip", FakeTree::new()).await;
    let session = session(&phone, "adb-save-zip").await;
    put_a_zip(&session).await;
    let edited = session.at("site.zip/site/site.conf");
    let save = session.a_save("site.conf", b"", session.look("site.conf").await);
    let resolved = get_volume_manager().resolve(&save.volume_id, &edited).await;
    let archive = resolved.volume.expect("the zip's volume");
    assert!(archive.routes_over_a_parent());
    saves_into_a_zip_land(&session, &*archive).await;
}

/// ❗ Every rename goes onto a name that was free: the phone's `mv -f` over a file is a rename on
/// one kernel and a copy on another.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn adb_a_save_never_moves_over_a_file() {
    let phone = dialed_phone_with("SAVEBACK05", "save-aside", FakeTree::new()).await;
    let session = session(&phone, "adb-save-aside").await;
    let before = phone.fake.requests().len();

    landed(
        session
            .save("site.conf", b"edited", session.look("site.conf").await)
            .await,
    );

    let moves: Vec<Vec<String>> = phone.fake.requests()[before..]
        .iter()
        .filter_map(|request| request.strip_prefix("shell,v2,raw:"))
        .map(cmdr_adb::testing::split_argv)
        .filter(|argv| argv[0] == "mv")
        .collect();
    let [aside, landing] = &moves[..] else {
        panic!("the original goes aside, then the new file takes its name: {moves:?}");
    };
    assert!(aside[2].ends_with("/site.conf") && !aside[3].ends_with("/site.conf"));
    assert!(landing[2].contains(STAGING_TEMP_MARKER) && landing[3].ends_with("/site.conf"));
    assert_ne!(aside[3], landing[2]);
}

/// The phone's connection goes in the middle of the upload and comes back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn adb_a_dropped_connection_is_waited_for() {
    let phone = dialed_phone_with("SAVEBACK06", "save-drop", FakeTree::new()).await;
    let session = session(&phone, "adb-save-drop").await;
    let edited = self_describing_bytes(8 * 1024 * 1024, "edited");
    let save = session.a_save("site.conf", &edited, session.look("site.conf").await);
    let fake: std::sync::Arc<FakeAdbServer> = std::sync::Arc::clone(&phone.fake);
    let (cut, waited) = (AtomicBool::new(false), std::sync::Arc::new(AtomicBool::new(false)));
    let says_it_waits = std::sync::Arc::clone(&waited);

    let outcome = session
        .run(save, move |progress, _| match progress {
            SaveProgress::Uploading { done, .. } if done > 0 && !cut.swap(true, Ordering::SeqCst) => {
                fake.drop_connections();
            }
            SaveProgress::WaitingForServer => says_it_waits.store(true, Ordering::SeqCst),
            _ => {}
        })
        .await;

    landed(outcome);
    assert!(waited.load(Ordering::SeqCst), "it said it waits");
    assert_eq!(session.read("site.conf").await, edited);
    assert_eq!(session.names().await, ["site.conf"]);
}

/// Unplugged for good in the middle of the upload: the file is as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn adb_an_unplugged_phone_keeps_its_file() {
    let phone = dialed_phone_with("SAVEBACK07", "save-unplug", FakeTree::new()).await;
    let session = session(&phone, "adb-save-unplug").await;
    let long = self_describing_bytes(8 * 1024 * 1024, "edited");
    let save = session.a_save("site.conf", &long, session.look("site.conf").await);
    let fake = std::sync::Arc::clone(&phone.fake);

    let outcome = session
        .run(save, move |progress, cancel| match progress {
            SaveProgress::Uploading { done, .. } if done > 0 => fake.stop(),
            // Nobody waits out the whole budget in a test.
            SaveProgress::WaitingForServer => cancel(),
            _ => {}
        })
        .await;

    assert!(
        matches!(
            outcome,
            cmdr_operations::SaveOutcome::Canceled | cmdr_operations::SaveOutcome::ServerAway
        ),
        "{outcome:?}"
    );
    let tree = phone.fake.tree();
    let kept = tree.lock_ignore_poison().file_bytes("/sdcard/save-unplug/site.conf");
    assert_eq!(kept.as_deref(), Some(ORIGINAL));
}
