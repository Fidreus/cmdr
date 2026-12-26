//! The scan preview picks the volume it reads, ❌ never its caller: a source a
//! route serves (inside a `.zip`, or inside a repo's `.git/<category>/` trees)
//! scans through that read-only volume, so the preview counts the entries the
//! copy will actually read. Read off the local disk, such a source has no inode,
//! walks 0 files, and the copy reuses that cached 0-file preview.

use cmdr_fs::testing::test_volume_id;
use cmdr_fs::volume::{VolumeId, root_volume_id};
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
async fn files_counted(engine: &TestOperations, volume_id: &VolumeId, sources: Vec<&AppPath>) -> usize {
    let sink = Arc::new(CollectorScanPreviewSink::new());
    let started = engine
        .start_scan_preview(
            Arc::clone(&sink) as Arc<dyn ScanPreviewEventSink>,
            Uuid::new_v4().to_string(),
            sources.into_iter().map(AppPath::to_owned).collect(),
            volume_id.clone(),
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

    let counted = files_counted(&engine, &root_volume_id(), vec![app_path!("/repo/bundle.zip/a.txt")]).await;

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

    let counted = files_counted(&engine, &root_volume_id(), vec![app_path!("/repo/.git/branches/a.txt")]).await;

    assert_eq!(counted, 1);
}

/// The first source decides, as a pane's selection lives in one folder: a plain
/// first source takes the local walk even when a later one is routed. Both files
/// are real, so the local walk counts 2; a routed pick would walk the routed
/// volume, which holds neither the plain file nor a second entry.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_routed_pick_asks_only_about_the_first_source() {
    let engine = TestOperations::new();
    engine.register_local_root();
    let dir = cmdr_fs::testing::TestDir::new("first_source_decides");
    let plain = dir.join("plain.txt");
    std::fs::write(&plain, b"x").expect("a file");
    let zip = dir.join("bundle.zip");
    std::fs::create_dir_all(&zip).expect("a folder named like an archive");
    std::fs::write(zip.join("a.txt"), b"x").expect("a file inside");
    let zip_path = crate::testing::app_path_of(&zip);
    let inner = crate::testing::app_path_of(&zip.join("a.txt"));
    engine.volumes().route(
        &zip_path,
        RoutedKind::Archive,
        Arc::new(InMemoryVolume::new("routed")) as Arc<dyn Volume>,
    );

    let counted = files_counted(
        &engine,
        &root_volume_id(),
        vec![&crate::testing::app_path_of(&plain), &inner],
    )
    .await;

    assert_eq!(counted, 2, "both files, through the local walk the first source picked");
}

/// A routed `resolve` that never answers (a wedged share) doesn't hold the dialog:
/// after the pick's bound the preview reads the parent volume instead.
#[tokio::test(start_paused = true)]
async fn a_routed_pick_that_never_answers_falls_back_to_the_parent_after_its_bound() {
    use crate::host::testing::{FakeVolumes, RecordingEngineEvents};
    use crate::host::{OperationVolumes, UnregisteredVolume, VolumeAnswer};
    use cmdr_fs::volume::ResolvedVolume;
    use cmdr_operation_log::rollback::VolumeLookup;

    struct Wedged(Arc<FakeVolumes>);
    impl VolumeLookup for Wedged {
        fn get(&self, id: &VolumeId) -> Option<Arc<dyn Volume>> {
            self.0.get(&test_volume_id(id.as_str()))
        }
    }
    impl OperationVolumes for Wedged {
        fn resolve<'a>(&'a self, _: &'a VolumeId, _: &'a AppPath) -> VolumeAnswer<'a, ResolvedVolume> {
            Box::pin(std::future::pending())
        }
        fn routes_over_its_parent(&self, _: &AppPath) -> bool {
            true
        }
        fn path_is_inside_archive<'a>(&'a self, v: &'a VolumeId, p: &'a AppPath) -> VolumeAnswer<'a, bool> {
            self.0.path_is_inside_archive(v, p)
        }
        fn path_crosses_archive_boundary<'a>(&'a self, v: &'a VolumeId, p: &'a AppPath) -> VolumeAnswer<'a, bool> {
            self.0.path_crosses_archive_boundary(v, p)
        }
        fn find_by_root(&self, r: &AppPath) -> Option<(VolumeId, Arc<dyn Volume>)> {
            self.0.find_by_root(r)
        }
        fn forget_archive_index(&self, p: &AppPath) {
            self.0.forget_archive_index(p);
        }
        fn on_volume_arrival(&self, l: Box<dyn Fn(&VolumeId) + Send + Sync>) {
            self.0.on_volume_arrival(l);
        }
        fn unregistered<'a>(&'a self, v: &'a VolumeId) -> VolumeAnswer<'a, UnregisteredVolume> {
            self.0.unregistered(v)
        }
    }

    let fake = Arc::new(FakeVolumes::default());
    fake.register(
        &root_volume_id(),
        crate::local_disk::folder_volume("Test root", "/", crate::host::testing::pane_order_host()),
    );
    let engine = crate::Operations::builder(Arc::new(Wedged(fake)), Arc::new(RecordingEngineEvents::default())).build();
    let dir = cmdr_fs::testing::TestDir::new("wedged_pick");
    let plain = dir.join("plain.txt");
    std::fs::write(&plain, b"x").expect("a file");

    let start = engine.start_scan_preview(
        Arc::new(CollectorScanPreviewSink::new()) as Arc<dyn ScanPreviewEventSink>,
        Uuid::new_v4().to_string(),
        vec![crate::testing::app_path_of(&plain)],
        root_volume_id(),
        50,
        ScanPreviewPurpose::Transfer,
        cmdr_fs::os_junk_files::OsJunkFiles::Include,
    );
    tokio::pin!(start);
    tokio::time::advance(Duration::from_secs(16)).await;
    let started = start.await.expect("the start returns once the bound passes");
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
            test_volume_id("an-unplugged-phone"),
            50,
            ScanPreviewPurpose::Transfer,
            cmdr_fs::os_junk_files::OsJunkFiles::Include,
        )
        .await;
    assert!(
        matches!(&refused, Err(ScanPreviewRefusal::SourceNotConnected { volume_id }) if volume_id.as_str() == "an-unplugged-phone"),
        "{refused:?}"
    );
}
