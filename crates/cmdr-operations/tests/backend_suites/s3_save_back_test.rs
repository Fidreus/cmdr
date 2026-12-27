//! A file edited in the person's own app, saved back to a live S3 bucket:
//! `network_save_back_test_support.rs`'s scenarios on both fixtures, one that takes conditional
//! writes and one that ignores them, and what an object keeps.
//!
//! The moments between a check and its write: `crates/cmdr-s3/src/volume/publish_test.rs`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cmdr_fs::volume::Volume;
use cmdr_s3::volume::testing::{
    FixtureService, GARAGE, S3Target, Seed, VERSITYGW, connect_fixture_through, fixture_port,
};

use super::network_save_back_server_test_support as save_back;
use super::network_save_back_test_support::{
    FILE, SaveSession, a_file_changed_meanwhile_stays, landed, saves_into_a_zip_land,
};
use super::outage_proxy_test_support::OutageProxy;
use super::s3_transfer_integration_test::place;

struct Bucket {
    session: SaveSession,
    target: S3Target,
    prefix: String,
}

impl Bucket {
    async fn on(service: FixtureService, what: &str) -> Self {
        let target = S3Target::Fixture(service);
        let (volume, prefix, dir) = place(&target, what).await;
        let session = save_back::session_over(volume, dir, &format!("s3-{}-{what}", target.name())).await;
        Self {
            session,
            target,
            prefix,
        }
    }

    /// Through a slow proxy of the cell's own.
    async fn through_a_proxy(service: FixtureService, what: &str) -> (Self, Arc<OutageProxy>) {
        let target = S3Target::Fixture(service);
        let proxy = Arc::new(OutageProxy::start_slow(fixture_port(service)).await);
        let volume = connect_fixture_through(proxy.port(), target.bucket()).await;
        let prefix = target.prefix(what);
        let dir: PathBuf = cmdr_operations::testing::std_view(volume.root()).join(prefix.trim_end_matches('/'));
        let session = save_back::session_over(Arc::new(volume) as Arc<dyn Volume>, dir, &format!("s3-{what}")).await;
        let bucket = Self {
            session,
            target,
            prefix,
        };
        (bucket, proxy)
    }

    async fn header(&self, name: &str) -> Option<String> {
        self.header_of(FILE, name).await
    }

    async fn header_of(&self, file: &str, name: &str) -> Option<String> {
        let key = format!("{}{file}", self.prefix);
        self.target.stored_header(self.target.bucket(), &key, name).await
    }

    /// Parts of an unfinished upload are billed and show in no listing.
    async fn no_upload_is_left(&self) {
        for _ in 0..100 {
            if (self.target.unfinished_uploads(self.target.bucket(), &self.prefix))
                .await
                .is_empty()
            {
                return;
            }
            // allowed-test-sleep: the poll's own cadence, over a listing only the server can answer
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("an unfinished upload stayed on {}", self.target.name());
    }

    async fn end(self) {
        self.target.clean(self.target.bucket(), &self.prefix).await;
    }
}

async fn saves_land_and_undo(service: FixtureService) {
    let bucket = Bucket::on(service, "save-back").await;
    save_back::saves_land_and_undo(&bucket.session).await;
    bucket.no_upload_is_left().await;
    bucket.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 fixture stack: s3-servers/start.sh (s3-fixture)"]
async fn s3_integration_saves_land_and_undo() {
    saves_land_and_undo(VERSITYGW).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 fixture stack: s3-servers/start.sh (s3-fixture)"]
async fn s3_integration_saves_land_and_undo_on_garage() {
    saves_land_and_undo(GARAGE).await;
}

/// ❗ A PUT that names none of these drops them all.
async fn a_save_keeps_what_the_object_wears(service: FixtureService) {
    let worn = [
        ("content-type", "text/x-site-conf"),
        ("cache-control", "max-age=300"),
        ("content-disposition", "inline"),
        ("content-language", "sv"),
        ("x-amz-meta-reviewed", "yes"),
        ("x-amz-meta-mode", "100640"),
    ];
    // Garage has neither tags nor these two (`s3-servers/README.md`).
    let versity_only = [
        ("expires", "Sun, 01 Dec 2030 16:00:00 GMT"),
        ("x-amz-website-redirect-location", "/elsewhere"),
    ];
    let bucket = Bucket::on(service, "save-worn").await;
    let key = format!("{}{FILE}", bucket.prefix);
    let mut headers = worn.to_vec();
    let has_tags = service == VERSITYGW;
    if has_tags {
        headers.extend(versity_only);
    }
    let mut seeded = headers.clone();
    if has_tags {
        seeded.push(("x-amz-tagging", "team=web%20%3D%20ops&keep="));
    }
    seeded.push(("x-amz-meta-md5chksum", "a-checksum-of-the-old-bytes"));
    let seed = Seed {
        key: &key,
        bytes: b"original",
        mtime: Some(std::time::UNIX_EPOCH + Duration::from_secs(1_600_000_000)),
    };
    bucket.target.seed_with(bucket.target.bucket(), &[seed], &seeded).await;
    let mut tags = bucket.target.stored_tags(bucket.target.bucket(), &key).await;
    tags.sort_unstable(); // a set, which VersityGW answers in any order
    assert_eq!(tags.len(), if has_tags { 2 } else { 0 });

    let session = &bucket.session;
    let before = session.look(FILE).await;
    assert_eq!(before.modified_at(), Some(1_600_000_000));
    let landed = landed(session.save(FILE, b"edited", before).await);

    let name = bucket.target.name();
    assert_eq!(session.read(FILE).await, b"edited", "{name}");
    for (header, value) in headers {
        assert_eq!(bucket.header(header).await.as_deref(), Some(value), "{name}: {header}");
    }
    let mut now = bucket.target.stored_tags(bucket.target.bucket(), &key).await;
    now.sort_unstable();
    assert_eq!(now, tags, "{name}");
    assert_eq!(
        bucket.header("x-amz-meta-md5chksum").await,
        None,
        "{name}: of the old bytes"
    );
    assert_eq!(
        bucket.header("x-amz-meta-mtime").await,
        None,
        "{name}: the server dates it"
    );
    assert!(landed.look.modified_at() > Some(1_600_000_000), "{name}");
    // Neither server has object ACLs, and both say so.
    assert!(!landed.unsure.any(), "{name}: {:?}", landed.unsure);
    bucket.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 fixture stack: s3-servers/start.sh (s3-fixture)"]
async fn s3_integration_a_save_keeps_what_the_object_wears() {
    a_save_keeps_what_the_object_wears(VERSITYGW).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 fixture stack: s3-servers/start.sh (s3-fixture)"]
async fn s3_integration_a_save_keeps_what_the_object_wears_on_garage() {
    a_save_keeps_what_the_object_wears(GARAGE).await;
}

async fn a_changed_file_stays(service: FixtureService) {
    let bucket = Bucket::on(service, "save-changed").await;
    a_file_changed_meanwhile_stays(&bucket.session, true).await;
    bucket.no_upload_is_left().await;
    bucket.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 fixture stack: s3-servers/start.sh (s3-fixture)"]
async fn s3_integration_a_file_changed_meanwhile_stays_and_the_edit_goes_beside_it() {
    a_changed_file_stays(VERSITYGW).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 fixture stack: s3-servers/start.sh (s3-fixture)"]
async fn s3_integration_a_file_changed_meanwhile_stays_and_the_edit_goes_beside_it_on_garage() {
    a_changed_file_stays(GARAGE).await;
}

async fn a_cancel_mid_upload_changes_nothing(service: FixtureService) {
    let (bucket, _proxy) = Bucket::through_a_proxy(service, "save-cancel").await;
    save_back::a_cancel_mid_upload_changes_nothing(&bucket.session).await;
    bucket.no_upload_is_left().await;
    bucket.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 fixture stack: s3-servers/start.sh (s3-fixture)"]
async fn s3_integration_a_cancel_mid_upload_changes_nothing() {
    a_cancel_mid_upload_changes_nothing(VERSITYGW).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 fixture stack: s3-servers/start.sh (s3-fixture)"]
async fn s3_integration_a_cancel_mid_upload_changes_nothing_on_garage() {
    a_cancel_mid_upload_changes_nothing(GARAGE).await;
}

/// ❗ And the upload it cut off goes once the server is back.
async fn a_dropped_connection_is_waited_for(service: FixtureService) {
    let (bucket, proxy) = Bucket::through_a_proxy(service, "save-drop").await;
    save_back::a_dropped_connection_is_waited_for(&bucket.session, &proxy).await;
    bucket.no_upload_is_left().await;
    bucket.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 fixture stack: s3-servers/start.sh (s3-fixture)"]
async fn s3_integration_a_dropped_connection_is_waited_for() {
    a_dropped_connection_is_waited_for(VERSITYGW).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 fixture stack: s3-servers/start.sh (s3-fixture)"]
async fn s3_integration_a_dropped_connection_is_waited_for_on_garage() {
    a_dropped_connection_is_waited_for(GARAGE).await;
}

/// The zip is an object like any other: a save of a file inside it keeps what the zip wears.
async fn a_save_into_a_zip_keeps_what_the_zip_wears(service: FixtureService) {
    let bucket = Bucket::on(service, "save-in-zip").await;
    let session = &bucket.session;
    let archive = save_back::a_zip_beside_it(session).await;
    let key = format!("{}site.zip", bucket.prefix);
    let worn = [
        ("content-type", "application/x-site"),
        ("cache-control", "max-age=300"),
        ("x-amz-meta-reviewed", "yes"),
    ];
    let mut seeded = worn.to_vec();
    let has_tags = service == VERSITYGW;
    if has_tags {
        seeded.push(("x-amz-tagging", "team=ops"));
    }
    let zip = session.read("site.zip").await;
    let seed = Seed {
        key: &key,
        bytes: &zip,
        mtime: None,
    };
    bucket.target.seed_with(bucket.target.bucket(), &[seed], &seeded).await;

    save_back::a_save_into_a_zip_lands_and_undoes(session, &*archive).await;

    let name = bucket.target.name();
    for (header, value) in worn {
        let now = bucket.header_of("site.zip", header).await;
        assert_eq!(now.as_deref(), Some(value), "{name}: {header}");
    }
    let tags = bucket.target.stored_tags(bucket.target.bucket(), &key).await;
    assert_eq!(tags.len(), usize::from(has_tags), "{name}");
    bucket.no_upload_is_left().await;
    bucket.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 fixture stack: s3-servers/start.sh (s3-fixture)"]
async fn s3_integration_a_save_into_a_zip_keeps_what_the_zip_wears() {
    a_save_into_a_zip_keeps_what_the_zip_wears(VERSITYGW).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 fixture stack: s3-servers/start.sh (s3-fixture)"]
async fn s3_integration_a_save_into_a_zip_keeps_what_the_zip_wears_on_garage() {
    a_save_into_a_zip_keeps_what_the_zip_wears(GARAGE).await;
}

async fn zip_saves_land(service: FixtureService) {
    let bucket = Bucket::on(service, "save-zip-meanwhile").await;
    let archive = save_back::a_zip_beside_it(&bucket.session).await;
    saves_into_a_zip_land(&bucket.session, &*archive).await;
    bucket.no_upload_is_left().await;
    bucket.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 fixture stack: s3-servers/start.sh (s3-fixture)"]
async fn s3_integration_saves_into_a_zip_land() {
    zip_saves_land(VERSITYGW).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 fixture stack: s3-servers/start.sh (s3-fixture)"]
async fn s3_integration_saves_into_a_zip_land_on_garage() {
    zip_saves_land(GARAGE).await;
}
