//! The rename handler on real synthetic disk images (macOS).
//!
//! `#[ignore]`d: each attaches a real APFS or HFS+ image. Hand-run with
//! `cargo nextest run -p cmdr --run-ignored only -E 'test(volume_lifecycle::platform::imp::rename_real_image::)'`,
//! or through `pnpm check disk-images`. Serialized in the `disk-image` nextest group,
//! and machine-wide by the harness's session lock.
//!
//! macOS renames a mounted volume by moving its mount point and posting one
//! `NSWorkspaceDidRenameVolumeNotification`, with no unmount in between. These prove
//! the handler keeps the volume's id and moves it to the new root, and tells the
//! panes it MOVED (so a pane deep inside keeps its place) rather than that it left.

use cmdr_fs::testing::disk_images::{DiskImage, DiskImageSession, ImageSpec};

use super::super::lifecycle::{handle_volume_mounted, handle_volume_renamed};
use crate::volume_lifecycle::testing::{OwnDrives, Said};

fn a_renamed_volume_keeps_its_id_at_its_new_root(spec: ImageSpec) {
    let own = OwnDrives::new();
    let session = DiskImageSession::acquire();
    let mut image = DiskImage::attach(&session, spec).expect("attach the image");
    let before = image.volumes()[0].mount_point.to_string_lossy().into_owned();
    handle_volume_mounted(&own, &before);
    let id = crate::volumes::volume_id_for_mount(&before);
    assert!(
        own.network.live.registry.get(&id).is_some(),
        "precondition: the volume is registered"
    );

    let after = image
        .rename_volume(0)
        .expect("rename the volume")
        .mount_point
        .to_string_lossy()
        .into_owned();
    handle_volume_renamed(&own, &before, &after);

    let serving = own
        .network
        .live
        .registry
        .get(&id)
        .expect("still registered under its id");
    assert_eq!(serving.root().wire(), after, "it serves from the new root");
    assert!(
        own.network
            .live
            .registry
            .find_by_root(std::path::Path::new(&before))
            .is_none(),
        "nothing finds it at the old root"
    );
    let said = own.news.said();
    let moved = Said::Moved {
        volume_id: id.to_string(),
        old_root: before,
        new_root: after,
    };
    assert!(said.contains(&moved), "the panes hear that it moved: {said:?}");

    own.network.live.registry.unregister(&id);
    image.force_detach().expect("detach the image");
}

#[test]
#[ignore = "attaches a real APFS disk image via hdiutil; run with --run-ignored"]
fn a_renamed_apfs_volume_keeps_its_id_at_its_new_root() {
    a_renamed_volume_keeps_its_id_at_its_new_root(ImageSpec::Apfs);
}

#[test]
#[ignore = "attaches a real HFS+ disk image via hdiutil; run with --run-ignored"]
fn a_renamed_hfs_volume_keeps_its_id_at_its_new_root() {
    a_renamed_volume_keeps_its_id_at_its_new_root(ImageSpec::Hfs);
}
