//! What a scan of picked items asks a server, on the wire.

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::volume::Volume;
use cmdr_fs::volume::host::listings::RecordingListings;

use super::fake_dav::FakeDav;
use super::testing::at;

/// Forty loose files picked in one folder cost forty PROPFINDs before a copy or a delete could say
/// how much it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn many_loose_files_of_one_folder_are_counted_by_one_listing() {
    let server = FakeDav::start().await;
    let names: Vec<String> = (0..40).map(|i| format!("f{i}.txt")).collect();
    for name in &names {
        server.put_file(name, b"0123456789");
    }
    let (unshown, _) = server.connected().await;
    let folder = at(&unshown, "tree");
    let volume = server
        .connected_beside(RecordingListings::new().with_shown_entry_count(&folder, 40))
        .await;
    let picked: Vec<AppPathBuf> = names.iter().map(|name| at(&volume, &format!("tree/{name}"))).collect();

    let before = server.requests("PROPFIND");
    let scan = volume.scan_for_copy_batch(&picked).await.expect("scans");
    assert_eq!(server.requests("PROPFIND") - before, 1);
    assert_eq!((scan.aggregate.file_count, scan.aggregate.total_bytes), (40, 400));
    assert!(
        scan.per_path
            .iter()
            .zip(&picked)
            .all(|((path, one), asked)| { path == asked && one.total_bytes == 10 && !one.top_level_is_directory })
    );

    let before = server.requests("PROPFIND");
    volume.scan_for_copy_batch(&picked[..3]).await.expect("scans");
    assert_eq!(
        server.requests("PROPFIND") - before,
        3,
        "a few are asked about one by one"
    );

    let before = server.requests("PROPFIND");
    unshown.scan_for_copy_batch(&picked).await.expect("scans");
    assert_eq!(
        server.requests("PROPFIND") - before,
        40,
        "a folder no pane shows may be huge"
    );
}
