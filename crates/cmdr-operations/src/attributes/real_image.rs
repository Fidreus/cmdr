//! A recursive Change attributes of a folder holding a mounted drive changes the folder's own
//! items and never enters the drive, on a synthetic APFS image mounted inside a test folder
//! (macOS). The in-memory volume has no mounts, so this is the wall's only pin.
//!
//! `#[ignore]`d: it attaches a real disk image. Hand-run with
//! `cargo nextest run -p cmdr-operations --run-ignored only -E 'test(attributes::real_image::)'`,
//! or through `pnpm check disk-images`. The fixture: `mount_boundary::test_support::NestedMount`.

use cmdr_fs::volume::root_volume_id;
use std::os::unix::fs::PermissionsExt as _;
use std::sync::Arc;

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::metadata::BitChange;
use cmdr_operation_log::types::Initiator;

use super::AttributesInside::Both;
use super::test_support::{config, mode_change, settled};
use crate::event_sinks::CollectorEventSink;
use crate::mount_boundary::test_support::NestedMount;
use crate::testing::{TestOperations, app_path_of};

fn mode(path: &std::path::Path) -> u32 {
    std::fs::symlink_metadata(path).expect("there").permissions().mode() & 0o7777
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "attaches a real disk image; run via `pnpm check disk-images`"]
async fn a_recursive_change_never_enters_a_mounted_drive() {
    let nested = NestedMount::mount();
    let folder = nested.folder();
    // allowed-std-join: a real disk image's native mount
    let (mine, precious) = (folder.join("mine.txt"), folder.join("mnt/precious.txt"));
    let precious_before = mode(&precious);
    let engine = TestOperations::new();
    engine
        .volumes()
        .register(&root_volume_id(), crate::host::testing::scratch_disk_root());
    let events = Arc::new(CollectorEventSink::new());

    engine
        .start_change_attributes(
            Arc::clone(&events) as _,
            root_volume_id(),
            vec![app_path_of(&folder)],
            config(mode_change(0o002, BitChange::On), Some(Both)),
            Initiator::User,
        )
        .await
        .expect("the change starts");
    settled(&events).await;

    let complete = events
        .complete
        .lock_ignore_poison()
        .first()
        .cloned()
        .expect("completed");
    assert_eq!(complete.attribute_skips.map(|s| s.other_drive), Some(1));
    assert_eq!(mode(&mine) & 0o002, 0o002, "the folder's own file changed");
    assert_eq!(mode(&precious), precious_before, "❗ the drive's file is never reached");
}
