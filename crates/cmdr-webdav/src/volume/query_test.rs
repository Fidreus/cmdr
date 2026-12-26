//! A folder's listing, as the fake server words it.

use cmdr_fs::volume::{Volume, VolumeError};

use super::super::fake_dav::FakeDav;
use super::super::fake_uploads::Listings;
use super::super::testing::child;

/// `listings_end_early` answers `false` because of this: a listing the server cut short is
/// an error, ❌ never a short one. A synchronize run that took it for whole would remove
/// the other side's copies of every file it left out.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_listing_the_server_cut_short_is_an_error() {
    let server = FakeDav::start().await;
    let (volume, _) = server.connected().await;
    for name in ["box", "box/a.txt", "box/b.txt"] {
        server.put_node(name, name == "box");
    }
    let folder = child(&child(volume.root(), "tree"), "box");
    let whole = volume.list_directory(&folder, None).await.expect("the whole folder");
    assert_eq!(whole.len(), 2);

    server.listings(Listings::CutShort);
    let short = volume.list_directory(&folder, None).await;

    assert!(matches!(short, Err(VolumeError::IoError { .. })), "got {short:?}");
    assert!(!volume.listings_end_early().await);
}
