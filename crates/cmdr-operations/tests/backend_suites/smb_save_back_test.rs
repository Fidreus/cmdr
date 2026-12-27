//! A file on a share edited in the person's own app and saved back over Cmdr's own connection:
//! what only a real server can say about the one-step replace, and what of the old file the new
//! one keeps.
//!
//! The scenarios are the shared ones (`network_save_back_test_support.rs`).

use std::time::SystemTime;

use cmdr_fs::metadata::{AttributeState, DosAttributes};
use cmdr_fs::testing::test_volume_id;
use cmdr_fs::volume::XattrReadMode;
use cmdr_operation_log::types::{Initiator, RollbackState};
use cmdr_operations::host::testing::RecordingEngineEvents;
use cmdr_operations::testing::{CollectorEventSink, TestOperationLog};
use cmdr_operations::{Operations, OriginalLook, SaveOutcome, SaveProgress, SaveRefusal};

use super::network_save_back_test_support::{
    ORIGINAL, SaveSession, a_cancel_mid_upload_leaves_the_file_alone, a_file_changed_meanwhile_stays, landed,
    put_a_zip, saves_into_a_zip_land, saves_land_one_after_another,
};
use super::network_transfer_test_support::{place_on, self_describing_bytes};
use super::outage_proxy_test_support::OutageProxy;
use super::smb_test_support::*;
use super::suite_host;
use cmdr_smb::volume::SmbVolume;

const TAGS: &str = "com.apple.metadata:_kMDItemUserTags";

/// `site.conf` in a folder of its own on `volume`.
pub(super) async fn session_on(volume: SmbVolume, what: &str) -> SaveSession {
    let base = test_dir_name();
    ensure_clean(&volume, &base).await;
    let volume: Arc<dyn Volume> = Arc::new(volume);
    let dir = PathBuf::from(base);
    volume
        .create_directory(&place_on(&*volume, &dir))
        .await
        .expect("the scratch dir");
    let id = test_volume_id(&format!("smb-{what}"));
    suite_host::volumes().register(&id, Arc::clone(&volume));
    SaveSession::new(volume, id, dir, what).await
}

async fn session(what: &str) -> SaveSession {
    session_on(make_docker_volume().await, what).await
}

/// `smb-consumer-fruit`, a Samba set up as a Mac-friendly NAS is: it keeps Finder tags.
async fn fruit_volume() -> SmbVolume {
    make_docker_volume_through(fruit_port(), suite_host::volume_host()).await
}

async fn dos(session: &SaveSession) -> DosAttributes {
    let state = session.server.read_attributes(&session.at("site.conf")).await;
    state.expect("reads").dos
}

async fn wear(session: &SaveSession, dos: DosAttributes) {
    let at = session.at("site.conf");
    let now = session.server.read_attributes(&at).await.expect("reads");
    let to = AttributeState { dos, ..now };
    session.server.write_attributes(&at, &to).await.expect("set");
}

async fn created(session: &SaveSession) -> Option<u64> {
    let entry = session.server.get_metadata(&session.at("site.conf")).await;
    entry.expect("there").created_at
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_saves_land_one_after_another() {
    let session = session("save-back").await;
    saves_land_one_after_another(&session).await;
    session.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_a_file_changed_meanwhile_stays() {
    let session = session("save-changed").await;
    a_file_changed_meanwhile_stays(&session, false).await;
    session.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_a_cancel_mid_upload_leaves_the_file_alone() {
    let session = session("save-cancel").await;
    a_cancel_mid_upload_leaves_the_file_alone(&session).await;
    session.end().await;
}

/// A zip on a share, which keeps what a file of its own keeps.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_saves_into_a_zip_land() {
    use cmdr_archive::{ArchiveFormat, ArchiveVolume};

    let session = session_on(fruit_volume().await, "save-in-zip").await;
    put_a_zip(&session).await;
    let zip = session.at("site.zip");
    let archive = ArchiveVolume::new_at(
        Arc::clone(&session.server),
        zip.clone(),
        ArchiveFormat::Zip,
        suite_host::volume_host(),
    );
    let archive: Arc<dyn Volume> = Arc::new(archive);
    suite_host::volumes().route_archive(&zip, Arc::clone(&archive));
    saves_into_a_zip_land(&session, &*archive).await;

    let tag = b"bplist00 a red tag".to_vec();
    session.server.write_xattr(&zip, TAGS, &tag).await.expect("tagged");
    let now = session.server.read_attributes(&zip).await.expect("reads");
    let hidden = AttributeState {
        dos: DosAttributes::HIDDEN,
        ..now
    };
    session.server.write_attributes(&zip, &hidden).await.expect("hidden");
    let edited = session.at("site.zip/site/site.conf");
    let look = OriginalLook::at(&*archive, &edited).await.expect("there").0;
    landed(session.save("site.zip/site/site.conf", b"once more", look).await);
    let state = session.server.read_attributes(&zip).await.expect("reads");
    assert!(state.dos.contains(DosAttributes::HIDDEN), "still hidden");
    let asked = std::slice::from_ref(&zip);
    let kept = session
        .server
        .read_xattr_many(asked, TAGS, XattrReadMode::Verified)
        .await;
    let kept = kept.into_iter().next().expect("one").expect("reads");
    assert_eq!(kept, Some(tag), "still tagged");
    session.end().await;
}

/// The file on the share gave up nothing but its bytes: it stays hidden, as old as it was, and
/// tagged.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_a_save_keeps_the_files_attributes_date_and_tags() {
    let volume = fruit_volume().await;
    assert!(volume.supports_xattrs(), "this share keeps tags");
    let session = session_on(volume, "save-wears").await;
    a_save_keeps_what_the_file_wore(&session).await;
    session.end().await;
}

async fn a_save_keeps_what_the_file_wore(session: &SaveSession) {
    let at = session.at("site.conf");
    let tag = b"bplist00 a red tag".to_vec();
    session.server.write_xattr(&at, TAGS, &tag).await.expect("tagged");
    let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1_400_000_000);
    let old = cmdr_fs::metadata::CarriedMetadata {
        created: Some(long_ago),
        ..Default::default()
    };
    session.server.apply_metadata(&at, &old, None).await;
    wear(session, DosAttributes::HIDDEN | DosAttributes::SYSTEM).await;

    for bytes in [b"short".to_vec(), self_describing_bytes(10 * 1024 * 1024, "long")] {
        let outcome = session.save("site.conf", &bytes, session.look("site.conf").await).await;
        let look = landed(outcome).look;
        assert_eq!(session.read("site.conf").await, bytes);
        assert_eq!(
            look,
            session.look("site.conf").await,
            "nothing touched it after the look"
        );
        let kept = dos(session).await;
        assert!(kept.contains(DosAttributes::HIDDEN | DosAttributes::SYSTEM), "{kept:?}");
        assert_eq!(created(session).await, Some(1_400_000_000));
        let read = session
            .server
            .read_xattr_many(std::slice::from_ref(&at), TAGS, XattrReadMode::Verified)
            .await;
        assert_eq!(read.into_iter().next().expect("one").expect("reads"), Some(tag.clone()));
    }
}

/// No app that saves in place could change it, so neither does this.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_a_read_only_file_is_refused() {
    let session = session("save-locked").await;
    a_read_only_file_is_refused(&session).await;
    session.end().await;
}

async fn a_read_only_file_is_refused(session: &SaveSession) {
    wear(session, DosAttributes::READ_ONLY).await;

    let outcome = session
        .save("site.conf", b"mine", session.look("site.conf").await)
        .await;

    assert!(
        matches!(outcome, SaveOutcome::Refused(SaveRefusal::NoPermission)),
        "{outcome:?}"
    );
    assert_eq!(session.read("site.conf").await, ORIGINAL);
    assert_eq!(session.names().await, ["site.conf"]);
    wear(session, DosAttributes::NONE).await;
}

/// The network goes in the middle of the upload and comes back: the save says it waits, then lands.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_a_dropped_connection_is_waited_for() {
    let proxy = Arc::new(OutageProxy::start(guest_port()).await);
    let through = make_docker_volume_through(proxy.port(), suite_host::volume_host()).await;
    let session = session_on(through, "save-drop").await;
    let edited = self_describing_bytes(24 * 1024 * 1024, "edited");
    let save = session.a_save("site.conf", &edited, session.look("site.conf").await);
    let has_waited = Arc::new(std::sync::atomic::AtomicBool::new(false));

    let (network, waited) = (Arc::clone(&proxy), Arc::clone(&has_waited));
    let cut = std::sync::atomic::AtomicBool::new(false);
    let outcome = session
        .run(save, move |progress, _| match progress {
            SaveProgress::Uploading { done, .. } if done > 0 && !cut.swap(true, Ordering::SeqCst) => network.cut(),
            SaveProgress::WaitingForServer => {
                waited.store(true, Ordering::SeqCst);
                network.restore();
            }
            _ => {}
        })
        .await;

    landed(outcome);
    assert!(has_waited.load(Ordering::SeqCst), "it said it waits");
    assert_eq!(session.read("site.conf").await, edited);
    assert_eq!(session.names().await, ["site.conf"], "the cut-off upload is gone");
    session.end().await;
}

struct KeptAt(PathBuf);

impl cmdr_operations::host::KeptOriginals for KeptAt {
    fn original_of<'a>(
        &'a self,
        _: &'a cmdr_operation_log::types::OperationId,
    ) -> std::pin::Pin<Box<dyn Future<Output = Option<PathBuf>> + Send + 'a>> {
        Box::pin(async { Some(self.0.clone()) })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires Docker SMB containers (./apps/desktop/test/smb-servers/start.sh)"]
async fn smb_integration_an_edit_undoes() {
    let what = "save-undo";
    let log = TestOperationLog::opened(what);
    let kept = cmdr_fs::testing::TestDir::new(what);
    std::fs::write(kept.join("original"), ORIGINAL).expect("kept");
    let engine = Operations::builder(
        suite_host::operation_volumes(),
        Arc::new(RecordingEngineEvents::default()),
    )
    .volume_host(suite_host::volume_host())
    .operation_log(log.log().clone())
    .kept_originals(Arc::new(KeptAt(kept.join("original"))))
    .build();
    let (volume, dir) = fixture().await;
    let id = test_volume_id("smb-save-undo");
    suite_host::volumes().register(&id, Arc::clone(&volume));
    let session = SaveSession::on(engine, log, volume, id, dir, what).await;
    landed(
        session
            .save("site.conf", b"edited", session.look("site.conf").await)
            .await,
    );

    let undo = session.engine.undo_edit(
        &session.op_id,
        Initiator::User,
        None,
        Arc::new(CollectorEventSink::new()),
    );
    let undone = undo.expect("it can be undone").ended().await.expect("it says how");

    assert_eq!(
        undone.report.final_state,
        RollbackState::RolledBack,
        "{:?}",
        undone.report
    );
    assert_eq!(session.read("site.conf").await, ORIGINAL);
    session.end().await;
}

/// Every scenario above on a real NAS, whose Samba isn't the fixtures': by hand only, over
/// `SMB2_TEST_NAS_{HOST,SHARE,USER,PASSWORD}`, inside the folder `CMDR_TEST_NAS_FOLDER` names. It
/// makes and removes one folder of its own in there per scenario and touches nothing beside it.
///
/// ```text
/// cargo nextest run -p cmdr-operations --test backend_suites --run-ignored all nas_saves
/// ```
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a real NAS, named by SMB2_TEST_NAS_* and CMDR_TEST_NAS_FOLDER"]
async fn nas_saves_land_keep_what_the_file_wore_and_replace_nobody_elses() {
    let env = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} isn't set"));
    let (host, share) = (env("SMB2_TEST_NAS_HOST"), env("SMB2_TEST_NAS_SHARE"));
    let (user, password) = (env("SMB2_TEST_NAS_USER"), env("SMB2_TEST_NAS_PASSWORD"));
    let within = PathBuf::from(env("CMDR_TEST_NAS_FOLDER"));
    let params = cmdr_smb::volume::SmbConnectionParams::new(&host, &share, 445, Some(&user), Some(&password));
    let nas_id = cmdr_fs::volume::smb_volume_id(&host, 445, &share);
    let connected = cmdr_smb::volume::connect_smb_volume(
        "nas",
        cmdr_smb::volume::MountAnchor::at_share_root("/Volumes/cmdr-nas-save-back"),
        &nas_id,
        params,
        suite_host::volume_host(),
    );
    let volume: Arc<dyn Volume> = Arc::new(connected.await.expect("the NAS answers"));
    let session = async |what: &str| {
        let dir = within.join(what);
        let made = volume.create_directory(&place_on(&*volume, &dir)).await;
        made.expect("a folder of its own");
        let id = test_volume_id(&format!("nas-{what}"));
        suite_host::volumes().register(&id, Arc::clone(&volume));
        SaveSession::new(Arc::clone(&volume), id, dir, what).await
    };

    let one = session("one-after-another").await;
    saves_land_one_after_another(&one).await;
    one.end().await;
    let two = session("changed-meanwhile").await;
    a_file_changed_meanwhile_stays(&two, false).await;
    two.end().await;
    let three = session("cancel").await;
    a_cancel_mid_upload_leaves_the_file_alone(&three).await;
    three.end().await;
    let four = session("wears").await;
    a_save_keeps_what_the_file_wore(&four).await;
    four.end().await;
    let five = session("read-only").await;
    a_read_only_file_is_refused(&five).await;
    five.end().await;
}
