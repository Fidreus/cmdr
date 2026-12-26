//! A listing the phone cut short: it names an object and then won't describe it, so the folder
//! holds more than its rows. The volume says so for as long as a folder's last listing did.

use cmdr_fs::app_path;
use cmdr_fs::volume::{ListingProgress, Volume};

use crate::testing::{connect_fixture, device_lock, test_connection_manager, volume_for};
use crate::virtual_device::setup_virtual_mtp_device;

/// The serial every virtual device registers under (`virtual_device.rs`).
const SERIAL: &str = "cmdr-e2e-virtual";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_that_wont_describe_an_object_says_its_listings_may_lack_some() {
    let _guard = device_lock().await;
    let fixture = setup_virtual_mtp_device();
    let trip = fixture.root().join("internal/Trip");
    std::fs::create_dir_all(&trip).expect("the fixture folder");
    std::fs::write(trip.join("shown.jpg"), "a").expect("the fixture file");
    std::fs::write(trip.join("kept back.jpg"), "b").expect("the fixture file");
    let manager = test_connection_manager();
    let device = connect_fixture(manager, fixture).await;
    let volume = volume_for(manager, &device, None).await;
    let folder = app_path!("/Trip");
    let no_ticks = |_: ListingProgress| {};

    let whole = volume.list_directory(folder, None).await.expect("list Trip");
    assert_eq!(whole.len(), 2);
    assert!(!volume.listings_end_early().await, "the phone described everything");
    let kept_back = whole
        .iter()
        .find(|entry| entry.name == "kept back.jpg")
        .and_then(|entry| entry.inode)
        .expect("the fixture holds it");

    assert!(mtp_rs::virtual_device::force_object_info_error(
        SERIAL,
        mtp_rs::ObjectHandle(kept_back),
        None
    ));
    // Both of the volume's foreground listings: with progress (a synchronize run's), and without.
    for with_progress in [true, false] {
        manager.clear_all_listing_caches().await;
        let on_progress: Option<&(dyn Fn(ListingProgress) + Sync)> = with_progress.then_some(&no_ticks);
        let short = volume.list_directory(folder, on_progress).await.expect("list Trip");
        assert_eq!(short.len(), 1, "the one it won't describe is no row: {short:?}");
        assert!(volume.listings_end_early().await, "with progress: {with_progress}");
    }

    mtp_rs::virtual_device::clear_object_info_errors(SERIAL);
    manager.clear_all_listing_caches().await;
    let whole = volume.list_directory(folder, None).await.expect("list Trip");
    assert_eq!(whole.len(), 2);
    assert!(!volume.listings_end_early().await, "it described everything again");

    device.teardown(manager).await;
}
