//! The scan preview picks the volume it reads, ❌ never its caller: a source a
//! route serves (inside a `.zip`, or inside a repo's `.git/<category>/` trees)
//! scans through that read-only volume, so the preview counts the entries the
//! copy will actually read. Read off the local disk, such a source has no inode,
//! walks 0 files, and the copy reuses that cached 0-file preview.

use std::sync::Arc;
use std::time::Duration;

use cmdr_fs::app_path;
use cmdr_fs::app_path::AppPath;
use cmdr_fs::testing::wait_until_async;
use cmdr_fs::volume::{InMemoryVolume, RoutedKind, Volume};
use uuid::Uuid;

use crate::event_sinks::CollectorScanPreviewSink;
use crate::host::ScanPreviewEventSink;
use crate::testing::TestOperations;
use crate::types::{ScanPreviewPurpose, ScanPreviewRefusal};

const WAIT: Duration = Duration::from_secs(10);

/// A routed volume holding two files under `under`, as an archive's or a repo's
/// portal holds its entries.
async fn routed_volume(under: &str) -> Arc<dyn Volume> {
    let volume = Arc::new(InMemoryVolume::new("routed"));
    volume
        .create_directory(AppPath::from_normalized(under).expect("canonical"))
        .await
        .expect("the route's root");
    for name in ["a.txt", "b.txt"] {
        volume
            .create_file(
                AppPath::from_normalized(&format!("{under}/{name}")).expect("canonical"),
                b"x",
            )
            .await
            .expect("a routed file");
    }
    volume
}

/// The files a preview of `sources` on `volume_id` counted, once it completes.
async fn files_counted(engine: &TestOperations, volume_id: &str, sources: Vec<&AppPath>) -> usize {
    let sink = Arc::new(CollectorScanPreviewSink::new());
    let started = engine
        .start_scan_preview(
            Arc::clone(&sink) as Arc<dyn ScanPreviewEventSink>,
            Uuid::new_v4().to_string(),
            sources.into_iter().map(AppPath::to_owned).collect(),
            volume_id.into(),
            50,
            ScanPreviewPurpose::Transfer,
            cmdr_fs::os_junk_files::OsJunkFiles::Include,
        )
        .await
        .expect("the scan starts");
    wait_until_async(WAIT, "the scan settles", || {
        !sink.complete.lock().expect("collector mutex").is_empty()
            || !sink.errors.lock().expect("collector mutex").is_empty()
    })
    .await;
    let counted = engine
        .get_scan_preview_totals(&started.preview_id)
        .map_or(0, |t| t.files_total);
    engine.cancel_scan_preview(&started.preview_id);
    counted
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_source_inside_an_archive_scans_through_the_archive_volume() {
    let engine = TestOperations::new();
    engine.register_local_root();
    let zip = app_path!("/repo/bundle.zip");
    engine
        .volumes()
        .route(zip, RoutedKind::Archive, routed_volume("/repo/bundle.zip").await);

    let counted = files_counted(&engine, "root", vec![app_path!("/repo/bundle.zip/a.txt")]).await;

    assert_eq!(counted, 1, "the archive's entry, not the local disk's nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_source_inside_a_git_portal_scans_through_the_portal_volume() {
    let engine = TestOperations::new();
    engine.register_local_root();
    let branches = app_path!("/repo/.git/branches");
    engine.volumes().route(
        branches,
        RoutedKind::GitPortal,
        routed_volume("/repo/.git/branches").await,
    );

    let counted = files_counted(&engine, "root", vec![app_path!("/repo/.git/branches/a.txt")]).await;

    assert_eq!(counted, 1);
}

/// The first source decides, as a pane's selection lives in one folder: a plain
/// first source takes the plain path even when a later one is routed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_routed_pick_asks_only_about_the_first_source() {
    let engine = TestOperations::new();
    engine.register_local_root();
    engine.volumes().route(
        app_path!("/repo/bundle.zip"),
        RoutedKind::Archive,
        routed_volume("/repo/bundle.zip").await,
    );
    let sink = Arc::new(CollectorScanPreviewSink::new());
    let started = engine
        .start_scan_preview(
            Arc::clone(&sink) as Arc<dyn ScanPreviewEventSink>,
            Uuid::new_v4().to_string(),
            vec![
                app_path!("/nowhere/plain.txt").to_owned(),
                app_path!("/repo/bundle.zip/a.txt").to_owned(),
            ],
            "root".into(),
            50,
            ScanPreviewPurpose::Transfer,
            cmdr_fs::os_junk_files::OsJunkFiles::Include,
        )
        .await
        .expect("the scan starts");
    wait_until_async(WAIT, "the local walk settles", || {
        !sink.errors.lock().expect("collector mutex").is_empty()
    })
    .await;
    engine.cancel_scan_preview(&started.preview_id);
}

/// A phone unplugged under a search-results pane leaves an id no volume answers
/// for. The preview refuses it with a typed reason, ❌ never falls back to
/// walking `adb://…` on the Mac: that walk can only fail, and the dialog would
/// offer a Retry that never works.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_volume_nothing_answers_for_is_refused_never_walked_locally() {
    let engine = TestOperations::new();
    engine.register_local_root();
    let refused = engine
        .start_scan_preview(
            Arc::new(CollectorScanPreviewSink::new()) as Arc<dyn ScanPreviewEventSink>,
            Uuid::new_v4().to_string(),
            vec![app_path!("/sdcard/DCIM/Camera/a.jpg").to_owned()],
            "an-unplugged-phone".into(),
            50,
            ScanPreviewPurpose::Transfer,
            cmdr_fs::os_junk_files::OsJunkFiles::Include,
        )
        .await;
    assert!(
        matches!(&refused, Err(ScanPreviewRefusal::SourceNotConnected { volume_id }) if volume_id == "an-unplugged-phone"),
        "{refused:?}"
    );
}
