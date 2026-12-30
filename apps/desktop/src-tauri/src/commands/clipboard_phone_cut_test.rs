//! A cut on a phone, pasted, canceled, and pasted again, over a virtual MTP device: the clipboard in
//! memory of the parent, and the app's own engine.

use super::*;
use crate::mtp::test_support::{connect_virtual_device, device_lock, teardown, volume_for};
use cmdr_mtp::virtual_device::rescan_virtual_device;

/// Cancel, "Paste again to move the rest.", ⌘V: it moves exactly the rest of a phone's cut, asks nothing, and
/// ❌ never takes a file that has a moved one's name since.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pasting_again_after_a_cancel_moves_exactly_the_rest_on_a_phone() {
    let _turn = TURN.lock().await;
    let _device = device_lock().await;
    let device = connect_virtual_device().await;
    let documents = device.root().join("internal/Documents");
    for folder in ["inbox", "second"] {
        std::fs::create_dir_all(documents.join(folder)).expect("a folder");
    }
    for name in ["a.jpg", "b.jpg", "c.jpg"] {
        std::fs::write(documents.join(name), b"mine").expect("a file");
    }
    std::fs::write(documents.join("inbox/b.jpg"), b"theirs").expect("a clash");
    rescan_virtual_device();
    let phone = cmdr_fs::volume::mtp_ids::mtp_volume_id(&device.id, device.storage_id);
    get_volume_manager().register(&phone, Arc::new(volume_for(&device, Some("/Documents")).await));
    let root = format!("mtp://{}/{}", device.id, device.storage_id);
    let facts = || VolumeFacts {
        volumes: vec![VolumeFact {
            id: phone.clone(),
            name: "Virtual phone".to_string(),
            kind: VolumeKind::Mtp,
            root: root.clone(),
            live: true,
            connection_state: None,
            earlier_roots: Vec::new(),
            index: IndexSources::none(&phone),
            share: None,
        }],
        mount_areas: Vec::new(),
    };
    let named =
        |names: &[&str]| -> Vec<String> { names.iter().map(|name| format!("{root}/Documents/{name}")).collect() };

    // As the pane names its rows.
    let rows = ["a.jpg", "b.jpg", "c.jpg"]
        .map(|name| format!("/Documents/{name}"))
        .to_vec();
    write_remote(key, facts(), phone.clone(), rows, ClipboardIntent::Cut, |files| {
        Ok(store::write_remote(&files.entry, files.names.join("\n")))
    })
    .await
    .expect("on the clipboard");
    let cut = store::read_remote().expect("the cut");

    let read = paste_read(facts()).await.expect("a read");
    assert_eq!(read.paths, named(&["a.jpg", "b.jpg", "c.jpg"]));
    let canceled = start_move(&read, &phone, "/Documents/inbox", ConflictResolution::Stop).await;
    crate::test_support::wait_until_async(SETTLE_BUDGET, "the clash is asked about", || {
        !canceled.events.conflicts.lock_ignore_poison().is_empty()
    })
    .await;
    app_engine().cancel_write_operation(&canceled.operation_id, false);
    canceled.wait().await;
    std::fs::write(documents.join("a.jpg"), b"new").expect("a newcomer");
    rescan_virtual_device();
    assert!(!canceled.settle());
    crate::test_support::wait_until_async(SETTLE_BUDGET, "the clipboard holds the rest", || {
        store::read_remote().is_some_and(|held| held != cut)
    })
    .await;
    assert_eq!(times_told(&canceled.operation_id), 1, "it says so, once");

    let again = paste_read(facts()).await.expect("a read");
    assert_eq!(again.paths, named(&["b.jpg", "c.jpg"]));
    assert!(again.is_cut && doubt(&again).is_none(), "it moves, and nothing asks");
    let moved = start_move(&again, &phone, "/Documents/second", ConflictResolution::Stop).await;
    moved.wait().await;
    assert!(moved.settle(), "everything moved");

    assert_eq!(
        std::fs::read(documents.join("a.jpg")).expect("the newcomer stays"),
        b"new"
    );
    for name in ["b.jpg", "c.jpg"] {
        assert!(!documents.join(name).exists());
        assert_eq!(
            std::fs::read(documents.join("second").join(name)).expect("moved"),
            b"mine"
        );
    }
    assert_eq!(store::read_remote(), None, "the cut is used up");
    assert_eq!(times_told(&moved.operation_id), 0, "there's no rest");
    get_volume_manager().unregister(&phone);
    teardown(device).await;
}
