//! On-demand folder sizes and the `Browse snapshots` row, through the app's own size plan. What the
//! other walkers meet there: `crates/cmdr-drives/src/restic/walker_exposure_tests.rs`.

use std::sync::Arc;

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::restic_view::VIRTUAL_ENTRY_NAME;
use cmdr_fs::volume::Volume;
use cmdr_listing::testing::TestListing;
use cmdr_local::LocalVolume;
use cmdr_restic::test_fixtures::FixtureRepo;

use crate::listing_index_sizes::count::plan;

/// On-demand folder sizes (⌥⇧⏎) plan the pane's folder rows, and the row is one
/// of them; it isn't a folder on the repo's volume, so the plan leaves it out
/// rather than walking 50 TB or reporting it unreadable. Space ON the row is a
/// person asking, and stays theirs.
#[tokio::test]
async fn folder_size_counting_skips_the_row_unless_asked_for_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let volume: Arc<dyn Volume> = Arc::new(LocalVolume::local_folder(
        "Test",
        dir.path(),
        crate::volume_host::host(),
    ));
    // A scratch path on disk, crossed in once: the tempdir is plain Unicode text.
    let repo = AppPathBuf::from_native(&dir.path().join("repo")).expect("a scratch folder is an app path");
    FixtureRepo::init("pw").write_into(volume.as_ref(), &repo).await;

    let mut entries = volume.list_directory(&repo, None).await.expect("lists the repo");
    let added = cmdr_listing::testing::decorate(
        crate::listing_host::listings(),
        "walker-count",
        &volume,
        &repo,
        &mut entries,
    )
    .await;
    assert_eq!(added, 1);
    // The row's path as the listing spells it (`C:/…` on Windows), ❌ never `Path::join`'s `\`.
    let row = entries
        .iter()
        .find(|entry| entry.name == VIRTUAL_ENTRY_NAME)
        .expect("the decorated listing holds the row")
        .path
        .wire()
        .into_owned();

    let listing = TestListing::new()
        .volume("walker-count")
        .path(&*repo.wire())
        .entries(entries)
        .overlay_rows(added)
        .insert(crate::listing_host::listings(), "restic_count_plan");

    let planned: Vec<String> = plan(listing.id(), true, None, |_| false)
        .expect("cached")
        .folders
        .into_iter()
        .map(|folder| folder.path)
        .collect();
    assert!(planned.iter().any(|path| path.ends_with("/snapshots")), "{planned:?}");
    assert!(!planned.contains(&row), "{planned:?}");

    let asked = plan(listing.id(), true, Some(std::slice::from_ref(&row)), |_| false).expect("cached");
    assert_eq!(asked.folders.len(), 1, "Space on the row counts it");
}
