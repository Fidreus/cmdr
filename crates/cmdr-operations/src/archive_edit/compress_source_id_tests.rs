//! A compress journals its source under the drive the caller named, also where another volume reads
//! the items: out of an archive, or a repo's snapshot. It once looked the reader up by its root, and
//! wrote that volume's queue lane into the history as if it were a drive's id, and left the drive
//! out of the busy ones, so Eject stayed on offer while the compress read from it.

use std::sync::Arc;

use cmdr_fs::app_path;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::test_volume_id;
use cmdr_fs::volume::{InMemoryVolume, RoutedKind, Volume, VolumeId};
use cmdr_operation_log::store::{open_read_connection, read_operation};
use cmdr_operation_log::types::{Initiator, OperationId};

use crate::event_sinks::CollectorEventSink;
use crate::host::OperationEventSink;
use crate::testing::{TestOperationLog, TestOperations};
use crate::types::VolumeCopyConfig;

/// An engine with a drive holding `/box.zip`, and `/box.zip/in.txt` served by a volume of its own.
async fn drive_with_an_archive(engine: &TestOperations, drive: &VolumeId) {
    let space = |name: &str| InMemoryVolume::new(name).with_space_info(10_000_000, 9_000_000);
    let disk = space("Drive");
    disk.create_file(app_path!("/box.zip"), b"zip")
        .await
        .expect("the archive");
    // Rooted at its own file, as an archive's volume is, so no registered drive has its root.
    let inside = space("Archive").with_root("/box.zip");
    inside.create_directory(app_path!("/box.zip")).await.expect("its root");
    inside
        .create_file(app_path!("/box.zip/in.txt"), b"in")
        .await
        .expect("a file in it");
    engine.volumes().register(drive, Arc::new(disk) as Arc<dyn Volume>);
    engine.volumes().route(
        app_path!("/box.zip"),
        RoutedKind::Archive,
        Arc::new(inside) as Arc<dyn Volume>,
    );
}

#[tokio::test]
async fn packing_items_out_of_an_archive_journals_the_drive_holding_it() {
    let log = TestOperationLog::new("compress_source_id");
    let engine = TestOperations::journaling_into(&log);
    let drive = test_volume_id("vol-drive");
    drive_with_an_archive(&engine, &drive).await;

    let events = Arc::new(CollectorEventSink::new());
    let started = engine
        .start_volume_compress(
            Arc::clone(&events) as Arc<dyn OperationEventSink>,
            drive.clone(),
            vec![app_path!("/box.zip/in.txt").to_owned()],
            drive.clone(),
            "/new.zip".to_string(),
            VolumeCopyConfig::default(),
            None,
            Initiator::User,
        )
        .await
        .expect("the compress starts");
    cmdr_fs::testing::wait_until_async(std::time::Duration::from_secs(10), "the compress settles", || {
        !events.settled.lock_ignore_poison().is_empty()
    })
    .await;

    let conn = open_read_connection(log.db()).expect("the history");
    let row = read_operation(&conn, &OperationId::from_wire(&started.operation_id))
        .expect("read")
        .expect("its row");
    assert_eq!(row.source_volume_id, Some(drive));
}

#[tokio::test]
async fn packing_items_out_of_an_archive_keeps_the_drive_holding_it_from_being_ejected() {
    let engine = TestOperations::new();
    let (drive, backup) = (test_volume_id("vol-drive"), test_volume_id("vol-backup"));
    drive_with_an_archive(&engine, &drive).await;
    let elsewhere = InMemoryVolume::new("Backup").with_space_info(10_000_000, 9_000_000);
    engine
        .volumes()
        .register(&backup, Arc::new(elsewhere) as Arc<dyn Volume>);

    engine
        .start_volume_compress(
            Arc::new(CollectorEventSink::new()) as Arc<dyn OperationEventSink>,
            drive.clone(),
            vec![app_path!("/box.zip/in.txt").to_owned()],
            backup.clone(),
            "/new.zip".to_string(),
            VolumeCopyConfig::default(),
            None,
            Initiator::User,
        )
        .await
        .expect("the compress starts");

    // One thread, and nothing awaited since the start: the operation is registered and hasn't run.
    assert_eq!(engine.busy_volume_ids(), vec![backup, drive]);
}
