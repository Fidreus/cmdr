//! A file edited in the person's own app, saved back to a live NFS export: `network_save_back_test_support.rs`'s
//! scenarios on knfsd, and what its files wear: a mode, an owner, and a group.

use std::sync::Arc;

use cmdr_fs::metadata::OwnerIds;
use cmdr_fs::volume::Volume;
use cmdr_nfs::NfsConnectionParams;
use cmdr_nfs::testing::{FIXTURE_IDENTITY, FIXTURE_INSECURE_EXPORT, connect, fixture_params, scratch_dir_at};

use super::network_save_back_server_test_support as save_back;
use super::network_save_back_test_support::{FILE, SaveSession, a_file_changed_meanwhile_stays, saves_into_a_zip_land};
use super::outage_proxy_test_support::OutageProxy;

/// A group the fixture's user is in beside their own.
const SECOND_GROUP: u32 = 2001;

async fn session_with(params: NfsConnectionParams, what: &str) -> SaveSession {
    let volume = connect(params).await.expect("the fixture's export mounts");
    let dir = cmdr_operations::testing::std_view(&scratch_dir_at(&volume, what).await);
    let session = save_back::session_over(Arc::new(volume) as Arc<dyn Volume>, dir, &format!("nfs-{what}")).await;
    session.chmod(FILE, 0o664).await;
    session
}

async fn session_on_the_export(what: &str) -> SaveSession {
    session_with(fixture_params(FIXTURE_INSECURE_EXPORT), what).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the NFS fixture stack: nfs-servers/start.sh (nfs-fixture)"]
async fn nfs_integration_saves_land_with_the_files_mode_and_group_and_undo() {
    let mut params = fixture_params(FIXTURE_INSECURE_EXPORT);
    params.identity.other_gids = vec![SECOND_GROUP];
    let session = session_with(params, "save-back").await;
    let owner = OwnerIds {
        user: FIXTURE_IDENTITY.uid,
        group: SECOND_GROUP,
    };
    let given = session.server.write_owner(&session.at(FILE), owner).await;
    assert_eq!(given.expect("their own group").owner, Some(owner));

    save_back::saves_land_and_undo(&session).await;

    let now = session.attributes(FILE).await;
    assert_eq!(now.mode, Some(0o664), "group write too");
    assert_eq!(now.owner, Some(owner));
    session.end().await;
}

/// A group they aren't in can't be given back, and the save says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the NFS fixture stack: nfs-servers/start.sh (nfs-fixture)"]
async fn nfs_integration_an_owner_the_server_refuses_leaves_the_file_as_it_is() {
    let session = session_on_the_export("save-owner").await;
    let before = session.attributes(FILE).await;
    let stranger = OwnerIds { user: 0, group: 0 };
    let after = session.server.write_owner(&session.at(FILE), stranger).await;
    assert_eq!(after.expect("a refusal is no error").owner, before.owner);
    session.end().await;
}

/// Its dates go down to the nanosecond, which tells two versions of one second apart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the NFS fixture stack: nfs-servers/start.sh (nfs-fixture)"]
async fn nfs_integration_a_file_changed_meanwhile_stays_and_the_edit_goes_beside_it() {
    let session = session_on_the_export("save-changed").await;
    a_file_changed_meanwhile_stays(&session, true).await;
    session.end().await;
}

/// Through a slow proxy of the cell's own.
async fn session_through_a_proxy(what: &str) -> (SaveSession, Arc<OutageProxy>) {
    let port = std::env::var("NFS_FIXTURE_NFS_PORT")
        .ok()
        .and_then(|port| port.parse().ok())
        .unwrap_or(15481);
    let proxy = Arc::new(OutageProxy::start_slow(port).await);
    let mut params = fixture_params(FIXTURE_INSECURE_EXPORT);
    params.server.port = Some(proxy.port());
    (session_with(params, what).await, proxy)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the NFS fixture stack: nfs-servers/start.sh (nfs-fixture)"]
async fn nfs_integration_a_cancel_mid_upload_changes_nothing() {
    let (session, _proxy) = session_through_a_proxy("save-cancel").await;
    save_back::a_cancel_mid_upload_changes_nothing(&session).await;
    session.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the NFS fixture stack: nfs-servers/start.sh (nfs-fixture)"]
async fn nfs_integration_a_dropped_connection_is_waited_for() {
    let (session, proxy) = session_through_a_proxy("save-drop").await;
    save_back::a_dropped_connection_is_waited_for(&session, &proxy).await;
    session.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the NFS fixture stack: nfs-servers/start.sh (nfs-fixture)"]
async fn nfs_integration_a_save_into_a_zip_lands_and_undoes() {
    let session = session_on_the_export("save-in-zip").await;
    let archive = save_back::a_zip_beside_it(&session).await;
    session.chmod("site.zip", 0o600).await;
    save_back::a_save_into_a_zip_lands_and_undoes(&session, &*archive).await;
    assert_eq!(session.attributes("site.zip").await.mode, Some(0o600), "still private");
    session.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the NFS fixture stack: nfs-servers/start.sh (nfs-fixture)"]
async fn nfs_integration_saves_into_a_zip_land() {
    let session = session_on_the_export("save-zip-meanwhile").await;
    let archive = save_back::a_zip_beside_it(&session).await;
    saves_into_a_zip_land(&session, &*archive).await;
    session.end().await;
}
