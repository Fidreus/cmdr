//! A file edited in the person's own app, saved back to a live SFTP server and undone: what only a
//! real server can say, its modes, its links, its owners, and its whole-second dates.
//!
//! The outcomes, the cancels, and the drops are the engine's own cells
//! (`src/save_back_tests.rs`, `src/rollback/edited_file_tests.rs`).

use std::path::Path;

use cmdr_fs::metadata::OwnerIds;
use cmdr_fs::volume::EntryKind;
use cmdr_operations::SaveOutcome;

use super::network_save_back_server_test_support as save_back;
use super::network_save_back_test_support::{FILE, SaveSession, a_file_changed_meanwhile_stays, saves_into_a_zip_land};
use super::sftp_test_support::{SftpFixture, fixture_on};

async fn session_on(server: SftpFixture, what: &str) -> SaveSession {
    let (volume, dir) = fixture_on(server, what).await;
    let session = save_back::session_over(volume, dir, &format!("sftp-{what}")).await;
    session.chmod(FILE, 0o664).await;
    session
}

/// On both servers: one renames over a file in one step if asked, the other can't.
async fn a_save_lands_with_the_servers_mode_and_undoes(server: SftpFixture, what: &str) {
    let session = session_on(server, what).await;
    save_back::saves_land_and_undo(&session).await;
    let now = session.attributes(FILE).await;
    assert_eq!(now.mode, Some(0o664), "group write too");
    assert!(
        now.owner.is_some(),
        "this server names owners, so `owner_changed` is an answer"
    );
    session.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SFTP fixture stack: sftp-servers/start.sh (sftp-fixture)"]
async fn sftp_integration_a_save_lands_with_the_servers_mode_and_undoes() {
    a_save_lands_with_the_servers_mode_and_undoes(SftpFixture::Stock, "save-back").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SFTP fixture stack: sftp-servers/start.sh (sftp-fixture)"]
async fn sftp_integration_a_save_lands_without_posix_rename() {
    a_save_lands_with_the_servers_mode_and_undoes(SftpFixture::NoPosixRename, "save-back-plain").await;
}

/// The user's own second group, on every server of the fixture.
const SECOND_GROUP: u32 = 2001;

/// The new file is made in the account's own group. It goes back to the one its original was in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SFTP fixture stack: sftp-servers/start.sh (sftp-fixture)"]
async fn sftp_integration_a_save_keeps_the_files_group() {
    let session = session_on(SftpFixture::Stock, "save-group").await;
    session.chmod(FILE, 0o640).await;
    let own = session.attributes(FILE).await.owner.expect("this server names owners");
    let shared = OwnerIds {
        group: SECOND_GROUP,
        ..own
    };
    let given = session.server.write_owner(&session.at(FILE), shared).await;
    assert_eq!(given.expect("their own group").owner, Some(shared));

    let outcome = session.save(FILE, b"edited", session.look(FILE).await).await;

    let SaveOutcome::Landed(landed) = outcome else {
        panic!("{outcome:?}");
    };
    assert!(!landed.owner_changed && !landed.mode_changed, "{landed:?}");
    let now = session.attributes(FILE).await;
    assert_eq!((now.owner, now.mode), (Some(shared), Some(0o640)));

    // A group they aren't in, and another user, are the server's to refuse.
    let stranger = OwnerIds { user: 0, group: 0 };
    let after = session.server.write_owner(&session.at(FILE), stranger).await;
    assert_eq!(after.expect("a refusal is no error").owner, Some(shared));
    session.end().await;
}

/// `sites-enabled/site` leads to `sites-available/site`: the edit goes there, and the link stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SFTP fixture stack: sftp-servers/start.sh (sftp-fixture)"]
async fn sftp_integration_a_save_through_a_link_replaces_what_it_leads_to() {
    let session = session_on(SftpFixture::Stock, "save-link").await;
    session
        .server
        .create_symlink(&session.at("enabled.conf"), Path::new("site.conf"))
        .await
        .expect("a link");

    let outcome = session
        .save("enabled.conf", b"edited through it", session.look("enabled.conf").await)
        .await;

    assert!(matches!(outcome, SaveOutcome::Landed(_)), "{outcome:?}");
    let link = session.at("enabled.conf");
    assert_eq!(
        session.server.entry_kind(&link).await.expect("there"),
        EntryKind::Symlink
    );
    let file = session.at("site.conf");
    assert_eq!(session.server.entry_kind(&file).await.expect("there"), EntryKind::File);
    assert_eq!(session.read("site.conf").await, b"edited through it");
    assert_eq!(
        session.attributes("site.conf").await.mode,
        Some(0o664),
        "the file's, ❌ the link's"
    );
    assert_eq!(session.names().await, ["enabled.conf", "site.conf"]);
    session.end().await;
}

/// Its dates are whole seconds, so their version has another size.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SFTP fixture stack: sftp-servers/start.sh (sftp-fixture)"]
async fn sftp_integration_a_file_changed_meanwhile_stays_and_the_edit_goes_beside_it() {
    let session = session_on(SftpFixture::Stock, "save-changed").await;
    a_file_changed_meanwhile_stays(&session, false).await;
    session.end().await;
}

/// What somebody else does to the zip, or to a file in it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SFTP fixture stack: sftp-servers/start.sh (sftp-fixture)"]
async fn sftp_integration_saves_into_a_zip_land() {
    let session = session_on(SftpFixture::Stock, "save-zip-meanwhile").await;
    let archive = save_back::a_zip_beside_it(&session).await;
    saves_into_a_zip_land(&session, &*archive).await;
    session.end().await;
}

// ── A file inside a zip on the server ────────────────────────────────────────

/// The zip is private, which the server's default for a new file isn't.
async fn a_save_into_a_servers_zip_lands_and_undoes(server: SftpFixture, what: &str) {
    let session = session_on(server, what).await;
    let archive = save_back::a_zip_beside_it(&session).await;
    session.chmod("site.zip", 0o600).await;
    save_back::a_save_into_a_zip_lands_and_undoes(&session, &*archive).await;
    assert_eq!(session.attributes("site.zip").await.mode, Some(0o600), "still private");
    session.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SFTP fixture stack: sftp-servers/start.sh (sftp-fixture)"]
async fn sftp_integration_a_save_into_a_servers_zip_lands_and_undoes() {
    a_save_into_a_servers_zip_lands_and_undoes(SftpFixture::Stock, "save-in-zip").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SFTP fixture stack: sftp-servers/start.sh (sftp-fixture)"]
async fn sftp_integration_a_save_into_a_servers_zip_lands_without_posix_rename() {
    a_save_into_a_servers_zip_lands_and_undoes(SftpFixture::NoPosixRename, "save-in-zip-plain").await;
}
