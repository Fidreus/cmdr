//! `InMemoryVolume` as the reference for "Change attributes": the shared contract, and the
//! knobs the engine's skip paths stand on.

use super::*;
use crate::app_path;
use crate::metadata::{
    AttributeChange, AttributeModel, AttributeModelAnswer, AttributeRefusal, AttributesUnavailable, BitChange,
    DosAttributes, UserFlags,
};
use crate::testing::app_path_of_wire;
use std::path::Path;

async fn seeded() -> InMemoryVolume {
    let volume = InMemoryVolume::new("Test").with_links();
    volume.create_file(app_path!("/a.txt"), b"a").await.unwrap();
    volume.create_file(app_path!("/b.txt"), b"b").await.unwrap();
    volume
        .create_symlink(app_path!("/link"), Path::new("/a.txt"))
        .await
        .unwrap();
    volume
}

#[tokio::test]
async fn the_double_keeps_the_shared_attributes_contract() {
    let volume = seeded().await;
    let (a, b) = (app_path!("/a.txt"), app_path!("/b.txt"));
    conformance::attributes::assert_attributes_round_trip(&volume, a).await;
    conformance::attributes::assert_a_change_keeps_each_items_other_bits(&volume, a, b).await;
    conformance::attributes::assert_attributes_never_follow_a_link(&volume, app_path!("/link"), a).await;
    conformance::attributes::assert_attributes_of_a_missing_path_are_not_found(&volume, app_path!("/gone.txt"), a)
        .await;
    conformance::attributes::assert_a_write_refuses_a_different_item(&volume, a).await;
}

#[tokio::test]
async fn the_mode_is_the_listings_and_the_flags_the_copys() {
    let volume = seeded().await;
    let a = app_path!("/a.txt");
    let current = volume.read_attributes(a).await.unwrap();
    let change = AttributeChange::NONE
        .with_mode(0o777, BitChange::Off)
        .with_flags(UserFlags::LOCKED, BitChange::On);
    volume.write_attributes(a, &change.target(&current)).await.unwrap();
    assert_eq!(
        volume.get_metadata(a).await.unwrap().permissions,
        0,
        "mode 000 lists as 0"
    );
    assert_eq!(volume.carried_metadata(a).unwrap().flags, UserFlags::LOCKED);
    assert_eq!(
        volume.read_attributes(a).await.unwrap().mode,
        Some(0),
        "and reads back as mode 000, never as no mode"
    );
}

#[tokio::test]
async fn a_subtree_can_offer_less_and_a_write_there_refuses_the_rest() {
    let volume = InMemoryVolume::new("Test")
        .with_attribute_model_under(
            "/stick",
            AttributeModelAnswer::Unavailable(AttributesUnavailable::NoPermissionsOnThisFilesystem),
        )
        .with_attribute_model_under("/linux", AttributeModelAnswer::Available(AttributeModel::POSIX));
    for path in ["/stick/a", "/linux/a", "/a"] {
        volume.create_file(&app_path_of_wire(path), b"x").await.unwrap();
    }
    assert_eq!(
        volume.attribute_model_at(app_path!("/stick/a")).await,
        AttributeModelAnswer::Unavailable(AttributesUnavailable::NoPermissionsOnThisFilesystem)
    );
    assert_eq!(
        volume.attribute_model_at(app_path!("/a")).await,
        AttributeModelAnswer::Available(InMemoryVolume::REFERENCE_ATTRIBUTE_MODEL)
    );

    let hide = AttributeChange::NONE.with_dos(DosAttributes::HIDDEN, BitChange::On);
    let on_linux = volume.read_attributes(app_path!("/linux/a")).await.unwrap();
    let refused = volume
        .write_attributes(app_path!("/linux/a"), &hide.target(&on_linux))
        .await
        .expect_err("a POSIX-only filesystem takes no DOS attribute");
    assert!(matches!(
        refused.refusal,
        AttributeRefusal::Volume(VolumeError::NotSupported)
    ));
    let chmod = AttributeChange::NONE.with_mode(0o700, BitChange::On);
    let on_stick = volume.read_attributes(app_path!("/stick/a")).await.unwrap();
    assert!(
        volume
            .write_attributes(app_path!("/stick/a"), &chmod.target(&on_stick))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_refusing_path_refuses_untouched() {
    let volume = seeded().await;
    let a = app_path!("/a.txt");
    volume.set_attribute_write_lie(
        a,
        AttributeWriteLie::Refuse(VolumeError::PermissionDenied {
            path: "/a.txt".into(),
            raw_os_error: Some(1),
        }),
    );
    let before = volume.read_attributes(a).await.unwrap();
    let refused = volume
        .write_attributes(
            a,
            &AttributeChange::NONE.with_mode(0o777, BitChange::On).target(&before),
        )
        .await
        .expect_err("refused");
    assert!(matches!(
        refused.refusal,
        AttributeRefusal::Volume(VolumeError::PermissionDenied { .. })
    ));
    assert!(refused.resulted.is_none());
    assert!(volume.read_attributes(a).await.unwrap().same_attributes(&before));
}

#[tokio::test]
async fn a_write_refused_midway_reports_what_it_left() {
    let volume = seeded().await;
    let a = app_path!("/a.txt");
    volume.set_attribute_write_lie(a, AttributeWriteLie::RefuseAfterTheMode(VolumeError::NotSupported));
    let before = volume.read_attributes(a).await.unwrap();
    let target = AttributeChange::NONE
        .with_mode(0o077, BitChange::Off)
        .with_flags(UserFlags::HIDDEN, BitChange::On)
        .target(&before);
    let refused = volume.write_attributes(a, &target).await.expect_err("refused");
    let left = *refused.resulted.expect("the mode landed");
    assert_eq!(left.mode, target.mode);
    assert_eq!(left.flags, before.flags, "the flags didn't");
    assert!(volume.read_attributes(a).await.unwrap().same_attributes(&left));
}

#[tokio::test]
async fn a_write_that_drops_a_bit_answers_what_landed() {
    let volume = seeded().await;
    let a = app_path!("/a.txt");
    volume.set_attribute_write_lie(a, AttributeWriteLie::DropsModeBits(0o2000));
    let before = volume.read_attributes(a).await.unwrap();
    let target = AttributeChange::NONE.with_mode(0o2000, BitChange::On).target(&before);
    let landed = volume.write_attributes(a, &target).await.expect("lands");
    assert_eq!(landed.mode, before.mode, "setgid dropped");
    assert!(!landed.same_attributes(&target));
}
