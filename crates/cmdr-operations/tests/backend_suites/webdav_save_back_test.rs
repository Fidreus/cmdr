//! A file edited in the person's own app, saved back to a live WebDAV server: `network_save_back_test_support.rs`'s
//! scenarios on `mod_dav`, whose ETags tell two versions of one second apart.

use std::sync::Arc;

use cmdr_fs::entry::VersionTag;
use cmdr_fs::volume::Volume;
use cmdr_fs::volume::host::VolumeHost;
use cmdr_fs::volume::host::credentials::InMemoryCredentials;
use cmdr_webdav::volume::connect_webdav_volume;
use cmdr_webdav::volume::testing::{FIXTURE_USER, fixture_target, scratch_dir_at};
use tokio_util::sync::CancellationToken;

use super::network_save_back_server_test_support as save_back;
use super::network_save_back_test_support::{
    FILE, SaveSession, a_file_changed_meanwhile_stays, landed, saves_into_a_zip_land,
};
use super::outage_proxy_test_support::OutageProxy;
use super::webdav_test_support::fixture;

async fn session_on_the_stock_server(what: &str) -> SaveSession {
    let (volume, dir) = fixture().await;
    save_back::session_over(volume, dir, &format!("webdav-{what}")).await
}

async fn version(session: &SaveSession) -> Option<VersionTag> {
    let entry = session.server.get_metadata(&session.at(FILE)).await;
    entry.expect("there").version
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the WebDAV fixture stack: webdav-servers/start.sh (webdav-fixture)"]
async fn webdav_integration_saves_land_and_undo() {
    let session = session_on_the_stock_server("save-back").await;
    assert!(version(&session).await.is_some(), "`mod_dav` names versions");
    save_back::saves_land_and_undo(&session).await;
    session.end().await;
}

/// Apache calls an ETag weak for a second after the write: it's the same version all along.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the WebDAV fixture stack: webdav-servers/start.sh (webdav-fixture)"]
async fn webdav_integration_a_file_nobody_touched_is_still_the_same_later() {
    let session = session_on_the_stock_server("save-weak").await;
    let landed = landed(session.save(FILE, b"edited", session.look(FILE).await).await);
    // allowed-test-sleep: Apache's ETag turns from weak to strong by the clock
    tokio::time::sleep(std::time::Duration::from_millis(2_100)).await;
    assert_eq!(landed.look, session.look(FILE).await);
    session.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the WebDAV fixture stack: webdav-servers/start.sh (webdav-fixture)"]
async fn webdav_integration_a_file_changed_meanwhile_stays_and_the_edit_goes_beside_it() {
    let session = session_on_the_stock_server("save-changed").await;
    a_file_changed_meanwhile_stays(&session, true).await;
    session.end().await;
}

/// Through a slow proxy of the cell's own.
async fn session_through_a_proxy(what: &str) -> (SaveSession, Arc<OutageProxy>) {
    let mut target = fixture_target("APACHE", 13480, FIXTURE_USER);
    let port = target.base_url.port().expect("a fixture port");
    let proxy = Arc::new(OutageProxy::start_slow(port).await);
    target.base_url.set_port(Some(proxy.port())).expect("a port");
    let params = target.params();
    let credentials = InMemoryCredentials::new().with_entry(
        &params.credential_service(),
        Some(&target.username),
        &target.username,
        &target.password,
    );
    let host = VolumeHost::builder()
        .runtime(tokio::runtime::Handle::current())
        .credentials(Arc::new(credentials))
        .build();
    let id = cmdr_fs::testing::test_volume_id(&format!("webdav-{what}-{}", proxy.port()));
    let volume = connect_webdav_volume("fixture", &id, params, host, CancellationToken::new())
        .await
        .expect("the fixture answers through the proxy");
    let dir = cmdr_operations::testing::std_view(&scratch_dir_at(&volume).await);
    let session = save_back::session_over(Arc::new(volume) as Arc<dyn Volume>, dir, &format!("webdav-{what}")).await;
    (session, proxy)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the WebDAV fixture stack: webdav-servers/start.sh (webdav-fixture)"]
async fn webdav_integration_a_cancel_mid_upload_changes_nothing() {
    let (session, _proxy) = session_through_a_proxy("save-cancel").await;
    save_back::a_cancel_mid_upload_changes_nothing(&session).await;
    session.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the WebDAV fixture stack: webdav-servers/start.sh (webdav-fixture)"]
async fn webdav_integration_a_dropped_connection_is_waited_for() {
    let (session, proxy) = session_through_a_proxy("save-drop").await;
    save_back::a_dropped_connection_is_waited_for(&session, &proxy).await;
    session.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the WebDAV fixture stack: webdav-servers/start.sh (webdav-fixture)"]
async fn webdav_integration_a_save_into_a_zip_lands_and_undoes() {
    let session = session_on_the_stock_server("save-in-zip").await;
    let archive = save_back::a_zip_beside_it(&session).await;
    save_back::a_save_into_a_zip_lands_and_undoes(&session, &*archive).await;
    session.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the WebDAV fixture stack: webdav-servers/start.sh (webdav-fixture)"]
async fn webdav_integration_saves_into_a_zip_land() {
    let session = session_on_the_stock_server("save-zip-meanwhile").await;
    let archive = save_back::a_zip_beside_it(&session).await;
    saves_into_a_zip_land(&session, &*archive).await;
    session.end().await;
}
