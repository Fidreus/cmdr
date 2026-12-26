//! `write-settled` names the drive an operation read from by its ID, whichever engine ran it. It
//! once carried the drive's display name after a copy, a move, and a bulk rename on a volume, so
//! nobody could match the event to a drive.

use std::sync::Arc;

use cmdr_fs::app_path;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::test_volume_id;
use cmdr_fs::volume::{InMemoryVolume, Volume, VolumeId};
use cmdr_operation_log::types::Initiator;

use crate::BulkRenameRow;
use crate::event_sinks::CollectorEventSink;
use crate::host::OperationEventSink;
use crate::source_binding::SourceFingerprint;
use crate::testing::TestOperations;
use crate::types::VolumeCopyConfig;

/// An engine with two drives whose names are nothing like their ids, `/a.txt` and `/out` on the first.
struct Rig {
    engine: TestOperations,
    from: VolumeId,
    to: VolumeId,
    source: Arc<InMemoryVolume>,
    events: Arc<CollectorEventSink>,
}

impl Rig {
    async fn new() -> Self {
        let engine = TestOperations::new();
        let (from, to) = (test_volume_id("vol-from"), test_volume_id("vol-to"));
        let drive = |name: &str| Arc::new(InMemoryVolume::new(name).with_space_info(10_000_000, 9_000_000));
        let (source, dest) = (drive("Holiday photos"), drive("Backups"));
        source.create_file(app_path!("/a.txt"), b"aaa").await.expect("a file");
        source.create_directory(app_path!("/out")).await.expect("a folder");
        engine.volumes().register(&from, Arc::clone(&source) as Arc<dyn Volume>);
        engine.volumes().register(&to, dest as Arc<dyn Volume>);
        let events = Arc::new(CollectorEventSink::new());
        Self {
            engine,
            from,
            to,
            source,
            events,
        }
    }

    fn sink(&self) -> Arc<dyn OperationEventSink> {
        Arc::clone(&self.events) as Arc<dyn OperationEventSink>
    }

    /// The drive the one operation on this rig settled under.
    async fn settled_under(&self) -> Option<VolumeId> {
        cmdr_fs::testing::wait_until_async(std::time::Duration::from_secs(10), "the operation settles", || {
            !self.events.settled.lock_ignore_poison().is_empty()
        })
        .await;
        self.events.settled.lock_ignore_poison()[0].volume_id.clone()
    }

    async fn moved_to(&self, to: &VolumeId, folder: &str) -> Option<VolumeId> {
        self.engine
            .start_volume_move(
                self.sink(),
                self.from.clone(),
                vec![app_path!("/a.txt").to_owned()],
                to.clone(),
                folder.to_string(),
                VolumeCopyConfig::default(),
                Initiator::User,
                None,
            )
            .await
            .expect("the move starts");
        self.settled_under().await
    }
}

#[tokio::test]
async fn a_copy_settles_under_the_id_of_the_drive_it_read() {
    let rig = Rig::new().await;
    rig.engine
        .start_volume_copy(
            rig.sink(),
            rig.from.clone(),
            vec![app_path!("/a.txt").to_owned()],
            rig.to.clone(),
            "/".to_string(),
            VolumeCopyConfig::default(),
            Initiator::User,
            None,
        )
        .await
        .expect("the copy starts");
    assert_eq!(rig.settled_under().await, Some(rig.from.clone()));
}

#[tokio::test]
async fn a_move_settles_under_the_id_of_the_drive_it_read() {
    let rig = Rig::new().await;
    assert_eq!(rig.moved_to(&rig.to, "/").await, Some(rig.from.clone()));
}

#[tokio::test]
async fn a_move_on_one_drive_settles_under_its_id() {
    let rig = Rig::new().await;
    assert_eq!(rig.moved_to(&rig.from, "/out").await, Some(rig.from.clone()));
}

#[tokio::test]
async fn a_bulk_rename_settles_under_its_drives_id() {
    let rig = Rig::new().await;
    let row = BulkRenameRow {
        row_id: "a".to_string(),
        source: app_path!("/a.txt").to_owned(),
        destination: app_path!("/b.txt").to_owned(),
        expected_fingerprint: SourceFingerprint::capture_remote(&*rig.source, app_path!("/a.txt"))
            .await
            .expect("a fingerprint"),
    };
    rig.engine
        .start_renames(rig.sink(), rig.from.clone(), vec![row], Initiator::User, None)
        .await
        .expect("the rename starts");
    assert_eq!(rig.settled_under().await, Some(rig.from.clone()));
}
