//! An edited file saved back to a live server, on top of `network_save_back_test_support.rs`: what
//! needs a kept original to undo to, or a network the cell can take away.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cmdr_archive::{ArchiveFormat, ArchiveVolume};
use cmdr_fs::testing::{TestDir, test_volume_id, wait_until_async};
use cmdr_fs::volume::Volume;
use cmdr_operation_log::types::{Initiator, OperationId, RollbackState};
use cmdr_operations::host::KeptOriginals;
use cmdr_operations::host::testing::RecordingEngineEvents;
use cmdr_operations::testing::{CollectorEventSink, TestOperationLog};
use cmdr_operations::{Operations, OriginalLook, SaveProgress};

use super::network_save_back_test_support::{
    EDIT_BYTES, FILE, LONG_EDIT_BYTES, ORIGINAL, SaveSession, ZIPPED, ZIPPED_TOO, bystander, cancels_mid_upload,
    landed, put_a_zip, saves_land_one_after_another,
};
use super::network_transfer_test_support::self_describing_bytes;
use super::outage_proxy_test_support::OutageProxy;
use super::suite_host;

/// The version every session here opened, kept.
struct Kept(TestDir);

impl KeptOriginals for Kept {
    fn original_of<'a>(&'a self, _: &'a OperationId) -> Pin<Box<dyn Future<Output = Option<PathBuf>> + Send + 'a>> {
        Box::pin(async { Some(self.0.join("original")) })
    }
}

/// `site.conf` in `dir` on `server`, open in an editor, with its original kept.
pub(super) async fn session_over(server: Arc<dyn Volume>, dir: PathBuf, what: &str) -> SaveSession {
    let id = test_volume_id(what);
    suite_host::volumes().register(&id, Arc::clone(&server));
    let log = TestOperationLog::opened(what);
    let kept = Kept(TestDir::new(what));
    std::fs::write(kept.0.join("original"), ORIGINAL).expect("kept");
    let engine = Operations::builder(
        suite_host::operation_volumes(),
        Arc::new(RecordingEngineEvents::default()),
    )
    .volume_host(suite_host::volume_host())
    .operation_log(log.log().clone())
    .kept_originals(Arc::new(kept))
    .build();
    SaveSession::on(engine, log, server, id, dir, what).await
}

/// Undoes every save of `session`.
pub(super) async fn undoes(session: &SaveSession) {
    let undo = session
        .engine
        .undo_edit(
            &session.op_id,
            Initiator::User,
            None,
            Arc::new(CollectorEventSink::new()),
        )
        .expect("it can be undone");
    let report = undo.ended().await.expect("it says how").report;
    assert_eq!(report.final_state, RollbackState::RolledBack, "{report:?}");
}

/// A save, the next one over it, and the undo of both.
pub(super) async fn saves_land_and_undo(session: &SaveSession) {
    saves_land_one_after_another(session).await;
    undoes(session).await;
    assert_eq!(session.read(FILE).await, ORIGINAL);
    assert_eq!(session.names().await, [FILE]);
}

/// Puts `site.zip` beside `site.conf` ([`put_a_zip`]), and answers the volume that serves it.
pub(super) async fn a_zip_beside_it(session: &SaveSession) -> Arc<dyn Volume> {
    put_a_zip(session).await;
    let zip = session.at("site.zip");
    let archive: Arc<dyn Volume> = Arc::new(ArchiveVolume::new_at(
        Arc::clone(&session.server),
        zip.clone(),
        ArchiveFormat::Zip,
        suite_host::volume_host(),
    ));
    suite_host::volumes().route_archive(&zip, Arc::clone(&archive));
    archive
}

/// A save of a file inside the zip, and its undo. Neither touches the other file in there.
pub(super) async fn a_save_into_a_zip_lands_and_undoes(session: &SaveSession, archive: &dyn Volume) {
    let look = async || {
        let looked = OriginalLook::at(archive, &session.at(ZIPPED)).await;
        looked.expect("there").0
    };
    let edited = self_describing_bytes(EDIT_BYTES, "edited");

    let saved = landed(session.save(ZIPPED, &edited, look().await).await);

    assert_eq!(saved.look, look().await);
    assert!(!saved.mode_changed && !saved.owner_changed);
    assert_eq!(session.read_in(archive, ZIPPED).await, edited);
    assert_eq!(session.read_in(archive, ZIPPED_TOO).await, bystander());
    assert_eq!(session.names().await, [FILE, "site.zip"], "no temp and no aside");
    undoes(session).await;
    assert_eq!(session.read_in(archive, ZIPPED).await, ORIGINAL);
    assert_eq!(session.read_in(archive, ZIPPED_TOO).await, bystander());
}

/// Canceled with bytes on their way, over a slow proxy: the server's file is as it was, and nothing
/// is beside it.
pub(super) async fn a_cancel_mid_upload_changes_nothing(session: &SaveSession) {
    cancels_mid_upload(session).await;
    session.only_the_file_is_left().await;
}

/// The connection drops with bytes on their way. `session` goes through `proxy`, a slow one; the save
/// says it waits, and lands by itself once the network is back.
pub(super) async fn a_dropped_connection_is_waited_for(session: &SaveSession, proxy: &Arc<OutageProxy>) {
    let bytes = self_describing_bytes(LONG_EDIT_BYTES, "dropped");
    let (cut, waited) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (cuts, was_cut, says) = (Arc::clone(proxy), Arc::clone(&cut), Arc::clone(&waited));
    let save = session.a_save(FILE, &bytes, session.look(FILE).await);
    let saving = session.run(save, move |said, _| match said {
        SaveProgress::Uploading { done, .. } if done > 0 && !was_cut.swap(true, Ordering::SeqCst) => cuts.cut(),
        SaveProgress::WaitingForServer => says.store(true, Ordering::SeqCst),
        _ => {}
    });
    let network = async {
        wait_until_async(Duration::from_secs(30), "the save waits for the server", || {
            waited.load(Ordering::SeqCst)
        })
        .await;
        proxy.restore();
    };
    let (outcome, ()) = tokio::join!(saving, network);
    assert!(cut.load(Ordering::SeqCst));
    let landed = landed(outcome);
    assert_eq!(session.read(FILE).await, bytes);
    assert_eq!(landed.look, session.look(FILE).await);
    session.only_the_file_is_left().await;
}
