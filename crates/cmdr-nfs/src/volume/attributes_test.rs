//! "Change attributes" against `fake_nfs.rs`: the shared contract, and the two refusals a
//! real server sends that the engine counts differently (`NOT_SYNC`, `PERM`).

use cmdr_fs::metadata::{AttributeRefusal, AttributeState};
use cmdr_fs::os_error::OsErrorClass;
use cmdr_fs::volume::host::VolumeHost;
use cmdr_fs::volume::{Volume, VolumeError, conformance};
use tokio_util::sync::CancellationToken;

use super::super::fake_nfs::{FakeNfs, proc};
use super::super::{NfsVolume, connect_with};
use crate::dial::DialOptions;

/// `NFS3ERR_PERM`: a `SETATTR` by someone who isn't the owner.
const NFS3ERR_PERM: u32 = 1;

async fn over_pipe(fake: &FakeNfs) -> NfsVolume {
    connect_with(
        "fake",
        fake.params(),
        VolumeHost::builder().runtime(tokio::runtime::Handle::current()).build(),
        fake.duplex_dialer(DialOptions::PRODUCTION),
        CancellationToken::new(),
    )
    .await
    .expect("the fake mounts")
}

fn at(volume: &NfsVolume, remote: &str) -> cmdr_fs::app_path::AppPathBuf {
    crate::volume::testing::app_path(volume, remote)
}

async fn chmod_target(volume: &NfsVolume, remote: &str, mode: u32) -> AttributeState {
    let current = volume.read_attributes(&at(volume, remote)).await.expect("reads");
    AttributeState {
        mode: Some(mode),
        ..current
    }
}

#[tokio::test]
async fn attributes_keep_the_shared_contract() {
    let fake = FakeNfs::new();
    fake.add_file("/a.txt", b"a");
    fake.add_file("/b.txt", b"b");
    fake.add_dir("/real");
    fake.add_link("/folder-link", "real");
    fake.add_link("/file-link", "a.txt");
    let volume = over_pipe(&fake).await;

    conformance::attributes::assert_attributes_round_trip(&volume, &at(&volume, "/a.txt")).await;
    conformance::attributes::assert_a_change_keeps_each_items_other_bits(
        &volume,
        &at(&volume, "/a.txt"),
        &at(&volume, "/b.txt"),
    )
    .await;
    conformance::attributes::assert_attributes_never_follow_a_link(
        &volume,
        &at(&volume, "/folder-link"),
        &at(&volume, "/real"),
    )
    .await;
    conformance::attributes::assert_attributes_never_follow_a_link(
        &volume,
        &at(&volume, "/file-link"),
        &at(&volume, "/a.txt"),
    )
    .await;
    conformance::attributes::assert_attributes_of_a_missing_path_are_not_found(
        &volume,
        &at(&volume, "/gone.txt"),
        &at(&volume, "/a.txt"),
    )
    .await;
    conformance::attributes::assert_a_write_refuses_a_different_item(&volume, &at(&volume, "/a.txt")).await;
}

/// ❗ The guard: the `SETATTR` carries the `ctime` its `LOOKUP` read, so an item changed in
/// between (another client's chmod) is refused by the server, untouched, as not the item read.
#[tokio::test]
async fn a_write_to_an_item_changed_since_its_read_is_refused_untouched() {
    let fake = FakeNfs::new();
    fake.add_file("/a.txt", b"a");
    let volume = over_pipe(&fake).await;
    let target = chmod_target(&volume, "/a.txt", 0o600).await;
    let before = volume.read_attributes(&at(&volume, "/a.txt")).await.unwrap();

    fake.change_before_next_setattr();
    let refused = volume
        .write_attributes(&at(&volume, "/a.txt"), &target)
        .await
        .expect_err("the guard refuses");

    assert!(
        matches!(refused.refusal, AttributeRefusal::NotTheScannedItem),
        "{refused:?}"
    );
    assert!(refused.resulted.is_none());
    assert_eq!(
        volume.read_attributes(&at(&volume, "/a.txt")).await.unwrap().mode,
        before.mode
    );
}

/// `NFS3ERR_PERM` on a `SETATTR` is "not the owner": it carries the OS's "not permitted"
/// class, which the engine counts as not the owner, ❌ never the bare no-access refusal.
#[tokio::test]
async fn a_chmod_by_someone_not_the_owner_is_refused_as_not_permitted() {
    let fake = FakeNfs::new();
    fake.add_file("/a.txt", b"a");
    let volume = over_pipe(&fake).await;
    let target = chmod_target(&volume, "/a.txt", 0o600).await;

    fake.refuse_next(proc::SETATTR, NFS3ERR_PERM);
    let refused = volume
        .write_attributes(&at(&volume, "/a.txt"), &target)
        .await
        .expect_err("the server refuses");

    let AttributeRefusal::Volume(error) = &refused.refusal else {
        panic!("a volume refusal: {refused:?}");
    };
    assert!(matches!(error, VolumeError::PermissionDenied { .. }), "{error:?}");
    // Windows numbers no "not permitted" errno, so there it carries none.
    if cfg!(unix) {
        assert_eq!(error.os_class(), Some(OsErrorClass::NotPermitted));
    }
    assert!(refused.resulted.is_none());
}

/// The export's root takes a change too: it has no parent to `LOOKUP` it in.
#[tokio::test]
async fn the_export_root_reads_and_takes_a_mode() {
    let fake = FakeNfs::new();
    let volume = over_pipe(&fake).await;
    let root = volume.root().to_owned();
    let before = volume.read_attributes(&root).await.expect("the root reads");
    let flipped = AttributeState {
        mode: before.mode.map(|mode| mode ^ 0o020),
        ..before
    };
    let written = volume.write_attributes(&root, &flipped).await.expect("lands");
    assert_eq!(written.mode, flipped.mode);
}
